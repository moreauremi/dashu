//! Chiffrement au repos des notes (SPEC, « Notes chiffrées au repos »).
//!
//! Le titre et le texte de chaque note sont rangés chiffrés dans la base :
//! AES-256-GCM, nonce aléatoire de 96 bits, et en données associées
//! l'identifiant de la note et le champ (un titre recopié dans une autre note,
//! ou dans le texte, ne se déchiffre pas). Forme rangée : `c1:` suivi du
//! base64 de « nonce ‖ texte chiffré ‖ tag » ; le préfixe versionné permet de
//! changer de clé plus tard. Un champ vide reste vide.
//!
//! La clé est un fichier à part (`cle-notes` à côté de la base, ou
//! `NOTES_KEY_FILE`), jamais dans la base ni dans ses sauvegardes. dashu le
//! crée au premier démarrage, seulement si aucune note chiffrée n'existe :
//! sinon il refuse de démarrer, au lieu de créer une clé qui ne déchiffrerait
//! rien. Perdre ce fichier, c'est perdre les notes (README, « Clé des notes »).
//!
//! La recherche passe par un index FTS5 sans contenu (`content=''`,
//! `detail=column`) : il garde les mots de chaque note, sans leur ordre ni le
//! texte. Extraits et surlignage se font après déchiffrement
//! (`notes::surligner`, `notes::extrait`).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Context, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};
use sqlx::{ConnectOptions, Connection, SqliteConnection, SqlitePool};

/// Préfixe de la version 1 du format (clé `cle-notes`, AES-256-GCM).
const PREFIXE: &str = "c1:";
/// Notes chiffrées par transaction au démarrage : peu à la fois, une note peut
/// peser près d'un Mo et le service n'a que 512 Mo.
const LOT: i64 = 20;

pub struct CleNotes {
    cle: LessSafeKey,
    /// Les 32 octets, pour comparer deux clés (`installer`) et en dériver
    /// d'autres ([`CleNotes::empreinte`]).
    octets: [u8; 32],
}

/// Jamais la clé dans un journal ou un message d'erreur.
impl std::fmt::Debug for CleNotes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CleNotes(…)")
    }
}

/// Une clé par serveur : globale plutôt que passée à chacune des fonctions qui
/// lisent une note (une trentaine, dont beaucoup ne reçoivent que la base).
static CLE: OnceLock<CleNotes> = OnceLock::new();

/// La clé du processus, posée au démarrage (`config::Config::load`).
pub fn cle() -> &'static CleNotes {
    CLE.get()
        .expect("clé des notes non chargée (Config::load la charge au démarrage)")
}

/// Pose la clé du processus. Une seconde clé différente est refusée : les
/// notes ne seraient plus lisibles qu'à moitié.
pub fn installer(cle: CleNotes) -> anyhow::Result<()> {
    let octets = cle.octets;
    let posee = CLE.get_or_init(|| cle);
    if posee.octets != octets {
        bail!("une autre clé des notes est déjà chargée dans ce processus");
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Champ {
    Titre,
    Texte,
    TableauTitre,
    TableauContenu,
}

impl CleNotes {
    pub fn depuis_octets(octets: [u8; 32]) -> Self {
        Self {
            cle: LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &octets).expect("clé AES-256")),
            octets,
        }
    }

    fn aad(id: i64, champ: Champ) -> String {
        match champ {
            Champ::Titre => format!("dashu note {id} titre"),
            Champ::Texte => format!("dashu note {id} texte"),
            Champ::TableauTitre => format!("dashu tableau {id} titre"),
            Champ::TableauContenu => format!("dashu tableau {id} contenu"),
        }
    }

    fn sceller(&self, note: i64, champ: Champ, clair: &str) -> String {
        if clair.is_empty() {
            return String::new();
        }
        let mut nonce = [0u8; 12];
        SystemRandom::new()
            .fill(&mut nonce)
            .expect("générateur aléatoire du système");
        let mut data = clair.as_bytes().to_vec();
        self.cle
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(Self::aad(note, champ).as_bytes()),
                &mut data,
            )
            .expect("chiffrement AES-GCM");
        let mut octets = nonce.to_vec();
        octets.extend(data);
        format!("{PREFIXE}{}", BASE64.encode(octets))
    }

    fn ouvrir(&self, note: i64, champ: Champ, range: &str) -> anyhow::Result<String> {
        if range.is_empty() {
            return Ok(String::new());
        }
        let illisible = || {
            // Le numéro d'un tableau ne va pas dans les journaux.
            let quoi = match champ {
                Champ::Titre | Champ::Texte => format!("note {note}"),
                Champ::TableauTitre | Champ::TableauContenu => "tableau".to_string(),
            };
            anyhow::anyhow!("{quoi} : texte chiffré illisible (clé des notes ou données abîmées)")
        };
        let octets = range
            .strip_prefix(PREFIXE)
            .and_then(|b64| BASE64.decode(b64).ok())
            .filter(|o| o.len() >= 12 + 16)
            .ok_or_else(illisible)?;
        let (nonce, chiffre) = octets.split_at(12);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| illisible())?;
        let mut data = chiffre.to_vec();
        let clair = self
            .cle
            .open_in_place(
                nonce,
                Aad::from(Self::aad(note, champ).as_bytes()),
                &mut data,
            )
            .map_err(|_| illisible())?;
        String::from_utf8(clair.to_vec()).map_err(|_| illisible())
    }

    /// Empreinte HMAC-SHA256 (hexadécimale) d'un texte, avec une clé dérivée de
    /// celle des notes et réservée à `usage`.
    pub fn empreinte(&self, usage: &str, texte: &str) -> String {
        let maitre = hmac::Key::new(hmac::HMAC_SHA256, &self.octets);
        let derivee = hmac::sign(&maitre, format!("dashu {usage}").as_bytes());
        let cle = hmac::Key::new(hmac::HMAC_SHA256, derivee.as_ref());
        hmac::sign(&cle, texte.as_bytes())
            .as_ref()
            .iter()
            .map(|o| format!("{o:02x}"))
            .collect()
    }

    /// Titre de la note `note`, sous sa forme rangée.
    pub fn titre_scelle(&self, note: i64, clair: &str) -> String {
        self.sceller(note, Champ::Titre, clair)
    }

    /// Texte (Markdown) de la note `note`, sous sa forme rangée.
    pub fn texte_scelle(&self, note: i64, clair: &str) -> String {
        self.sceller(note, Champ::Texte, clair)
    }

    pub fn titre(&self, note: i64, range: &str) -> anyhow::Result<String> {
        self.ouvrir(note, Champ::Titre, range)
    }

    pub fn texte(&self, note: i64, range: &str) -> anyhow::Result<String> {
        self.ouvrir(note, Champ::Texte, range)
    }

    /// Titre du tableau `id` (src/tableaux), sous sa forme rangée.
    pub fn titre_de_tableau_scelle(&self, id: i64, clair: &str) -> String {
        self.sceller(id, Champ::TableauTitre, clair)
    }

    /// Contenu du tableau `id`, sous sa forme rangée.
    pub fn contenu_de_tableau_scelle(&self, id: i64, clair: &str) -> String {
        self.sceller(id, Champ::TableauContenu, clair)
    }

    pub fn titre_de_tableau(&self, id: i64, range: &str) -> anyhow::Result<String> {
        self.ouvrir(id, Champ::TableauTitre, range)
    }

    pub fn contenu_de_tableau(&self, id: i64, range: &str) -> anyhow::Result<String> {
        self.ouvrir(id, Champ::TableauContenu, range)
    }
}

/// Chemin du fichier de la clé : `NOTES_KEY_FILE`, sinon `cle-notes` à côté
/// de la base (comme le fichier `secret`).
pub fn chemin(fichier: Option<String>, base: &Path) -> PathBuf {
    match fichier {
        Some(f) => PathBuf::from(f.trim()),
        None => match base.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir.join("cle-notes"),
            _ => PathBuf::from("cle-notes"),
        },
    }
}

/// Lit la clé, ou la crée s'il n'y a encore aucune note chiffrée ; vérifie
/// qu'elle ouvre les notes chiffrées de la base. Les messages ne contiennent
/// que le chemin du fichier, jamais la clé.
pub async fn charger(chemin: &Path, db: &SqlitePool) -> anyhow::Result<CleNotes> {
    let mut conn = db.acquire().await?;
    let temoin = temoin(&mut conn).await?;
    let cle = if chemin.exists() {
        lire(chemin)?
    } else {
        if temoin.is_some() {
            bail!(
                "clé des notes absente ({}) alors que la base contient des notes chiffrées : \
                 sans elle, elles sont illisibles. Remets la copie sauvegardée \
                 (/var/backups/dashu-cle, README « Clé des notes ») ; dashu n'en crée pas une autre.",
                chemin.display()
            );
        }
        creer(chemin)?
    };
    verifier(&cle, temoin, chemin)?;
    Ok(cle)
}

/// `dashu cle-notes verifier <base> <clé>` (dashu-restore) : la clé ouvre-t-elle
/// les notes chiffrées de cette base ? Une base sans note chiffrée (d'avant
/// 0051, ou vide) s'ouvre avec n'importe quelle clé, même absente. La base est
/// ouverte en lecture seule : une sauvegarde n'est pas touchée.
pub async fn ouvre_la_base(base: &Path, chemin: &Path) -> anyhow::Result<()> {
    let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(base)
        .read_only(true)
        .connect()
        .await
        .with_context(|| format!("ouverture de {}", base.display()))?;
    let chiffree: bool = sqlx::query_scalar(
        "SELECT count(*) > 0 FROM pragma_table_info('notes') WHERE name = 'encrypted'",
    )
    .fetch_one(&mut conn)
    .await?;
    let temoin = if chiffree {
        temoin(&mut conn).await?
    } else {
        None
    };
    conn.close().await?;
    if temoin.is_some() {
        verifier(&lire(chemin)?, temoin, chemin)?;
    }
    Ok(())
}

/// De quoi vérifier la clé : un numéro et ses deux textes chiffrés.
struct Temoin {
    id: i64,
    champs: [(Champ, String); 2],
}

/// Une note chiffrée non vide, sinon un tableau (src/tableaux) : une base sans
/// note mais avec des tableaux a besoin de la même clé.
async fn temoin(conn: &mut SqliteConnection) -> sqlx::Result<Option<Temoin>> {
    let note: Option<(i64, String, String)> = sqlx::query_as(
        "SELECT id, title, body_md FROM notes WHERE encrypted = 1 AND (title != '' OR body_md != '') LIMIT 1",
    )
    .fetch_optional(&mut *conn)
    .await?;
    if let Some((id, titre, texte)) = note {
        return Ok(Some(Temoin {
            id,
            champs: [(Champ::Titre, titre), (Champ::Texte, texte)],
        }));
    }
    // Une sauvegarde d'avant 0074 n'a pas la table.
    let tableaux: bool = sqlx::query_scalar(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'tableaux'",
    )
    .fetch_one(&mut *conn)
    .await?;
    if !tableaux {
        return Ok(None);
    }
    let tableau: Option<(i64, String, String)> = sqlx::query_as(
        "SELECT id, titre, contenu FROM tableaux WHERE titre != '' OR contenu != '' LIMIT 1",
    )
    .fetch_optional(conn)
    .await?;
    Ok(tableau.map(|(id, titre, contenu)| Temoin {
        id,
        champs: [
            (Champ::TableauTitre, titre),
            (Champ::TableauContenu, contenu),
        ],
    }))
}

/// Lit le fichier de la clé : 64 caractères hexadécimaux.
fn lire(chemin: &Path) -> anyhow::Result<CleNotes> {
    let texte = std::fs::read_to_string(chemin)
        .with_context(|| format!("lecture de la clé des notes {}", chemin.display()))?;
    let mut octets = [0u8; 32];
    let hex = texte.trim();
    let valide = hex.len() == 64
        && hex.is_ascii()
        && (0..32).all(|i| match u8::from_str_radix(&hex[2 * i..2 * i + 2], 16) {
            Ok(o) => {
                octets[i] = o;
                true
            }
            Err(_) => false,
        });
    if !valide {
        bail!(
            "{} : clé des notes mal formée (64 caractères hexadécimaux attendus)",
            chemin.display()
        );
    }
    Ok(CleNotes::depuis_octets(octets))
}

fn verifier(cle: &CleNotes, temoin: Option<Temoin>, chemin: &Path) -> anyhow::Result<()> {
    if let Some(temoin) = temoin
        && temoin
            .champs
            .iter()
            .any(|(champ, range)| cle.ouvrir(temoin.id, *champ, range).is_err())
    {
        bail!(
            "la clé des notes ({}) n'ouvre pas les notes chiffrées de cette base : \
             remets la bonne clé (README « Clé des notes »)",
            chemin.display()
        );
    }
    Ok(())
}

fn creer(chemin: &Path) -> anyhow::Result<CleNotes> {
    let mut octets = [0u8; 32];
    SystemRandom::new()
        .fill(&mut octets)
        .expect("générateur aléatoire du système");
    let hex: String = octets.iter().map(|o| format!("{o:02x}")).collect();
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    let mut fichier = open
        .open(chemin)
        .with_context(|| format!("création de la clé des notes {}", chemin.display()))?;
    use std::io::Write;
    writeln!(fichier, "{hex}")
        .and_then(|()| fichier.sync_all())
        .with_context(|| format!("écriture de la clé des notes {}", chemin.display()))?;
    tracing::info!(fichier = %chemin.display(), "clé des notes créée");
    Ok(CleNotes::depuis_octets(octets))
}

/// Titre et texte en clair de la note `id` (`None` si elle vient d'être
/// supprimée). Les listes trient les identifiants seuls puis lisent ainsi
/// chaque note : une note peut peser près d'un Mo, le service a 512 Mo.
pub async fn lire_note(db: &SqlitePool, id: i64) -> anyhow::Result<Option<(String, String)>> {
    Lecteur::ouvrir(db).await?.lire(id).await
}

/// Lit plusieurs notes l'une après l'autre sur une seule connexion : une
/// liste de 300 notes ne refait pas 300 fois la queue du pool (chaque note
/// reste lue seule, son texte n'est gardé que le temps de l'appelant).
pub struct Lecteur(sqlx::pool::PoolConnection<sqlx::Sqlite>);

impl Lecteur {
    pub async fn ouvrir(db: &SqlitePool) -> sqlx::Result<Self> {
        Ok(Self(db.acquire().await?))
    }

    /// Comme [`lire_note`].
    pub async fn lire(&mut self, id: i64) -> anyhow::Result<Option<(String, String)>> {
        let row: Option<(String, String)> =
            sqlx::query_as("SELECT title, body_md FROM notes WHERE id = ?")
                .bind(id)
                .fetch_optional(&mut *self.0)
                .await?;
        let cle = cle();
        row.map(|(t, b)| Ok((cle.titre(id, &t)?, cle.texte(id, &b)?)))
            .transpose()
    }
}

/// Remet la note `id` dans l'index de recherche, avec son titre et son texte
/// en clair (l'index garde les mots, pas le texte : `content=''`). La
/// suppression d'une note retire ses mots par un déclencheur (0051).
pub async fn indexer(
    conn: &mut SqliteConnection,
    id: i64,
    titre: &str,
    texte: &str,
) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM notes_fts WHERE rowid = ?", id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "INSERT INTO notes_fts (rowid, title, body_md) VALUES (?, ?, ?)",
        id,
        titre,
        texte
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Écrit le titre et le texte chiffrés de la note `id` et la réindexe (sans
/// toucher à `updated_at` ni à `revision` : à l'appelant de le faire).
pub async fn ecrire(
    conn: &mut SqliteConnection,
    id: i64,
    titre: &str,
    texte: &str,
) -> sqlx::Result<()> {
    let cle = cle();
    let (t, b) = (cle.titre_scelle(id, titre), cle.texte_scelle(id, texte));
    sqlx::query!(
        "UPDATE notes SET title = ?, body_md = ?, encrypted = 1 WHERE id = ?",
        t,
        b,
        id
    )
    .execute(&mut *conn)
    .await?;
    indexer(conn, id, titre, texte).await
}

/// Chiffre les notes encore en clair (celles d'avant 0051), par lots d'une
/// transaction : une coupure n'en perd aucune, le démarrage suivant reprend.
/// Rend le nombre de notes chiffrées ; s'il y en a, `effacer_le_clair` ensuite.
pub async fn chiffrer_existantes(db: &SqlitePool) -> anyhow::Result<u64> {
    let mut total = 0u64;
    loop {
        let mut tx = db.begin().await?;
        let lot: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT id, title, body_md FROM notes WHERE encrypted = 0 ORDER BY id LIMIT ?",
        )
        .bind(LOT)
        .fetch_all(&mut *tx)
        .await?;
        if lot.is_empty() {
            break;
        }
        for (id, titre, texte) in &lot {
            ecrire(&mut tx, *id, titre, texte).await?;
        }
        tx.commit().await?;
        total += lot.len() as u64;
    }
    if total > 0 {
        tracing::info!(notes = total, "notes chiffrées au repos");
    }
    Ok(total)
}

/// Fusionne chaque index de recherche (notes, noms des fichiers) en un seul
/// segment : les mots d'une note supprimée ou réécrite n'y restent pas en
/// attendant une fusion (FTS5 garde les anciens segments jusque-là). Après le
/// chiffrement, la purge de la corbeille et la suppression d'un compte.
pub async fn compacter_index(conn: &mut SqliteConnection) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO notes_fts (notes_fts) VALUES ('optimize')")
        .execute(&mut *conn)
        .await?;
    sqlx::query("INSERT INTO files_fts (files_fts) VALUES ('optimize')")
        .execute(conn)
        .await?;
    Ok(())
}

/// Index compacté, VACUUM puis journal WAL vidé, pour que l'ancien clair ne
/// reste pas dans les pages libres (les pages réécrites ensuite sont mises à zéro par
/// `secure_delete`, `db.rs`). Sur une connexion à part, aucune autre ouverte :
/// VACUUM change le schéma, et les requêtes gardées par les connexions d'un
/// pool échouent ensuite (« no such table », vu en test). Un échec (base plus
/// grosse que la mémoire du service : temp_store = memory) est signalé, pas
/// bloquant : le chiffrement, lui, est fait.
pub async fn effacer_le_clair(database_url: &str) {
    let nettoyage = async {
        let mut conn = crate::db::options(database_url)?.connect().await?;
        compacter_index(&mut conn).await?;
        let vacuum = sqlx::query("VACUUM").execute(&mut conn).await;
        // Le journal est vidé même si VACUUM échoue : il garde aussi du clair.
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&mut conn)
            .await?;
        conn.close().await?;
        vacuum?;
        anyhow::Ok(())
    };
    if let Err(e) = nettoyage.await {
        tracing::warn!(erreur = %e, "VACUUM après chiffrement impossible : l'ancien clair peut rester dans les pages libres");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour_et_donnees_associees() {
        let cle = CleNotes::depuis_octets([7; 32]);
        let range = cle.texte_scelle(1, "Réseau : VLAN 10");
        assert!(range.starts_with("c1:"));
        assert!(!range.contains("VLAN"));
        assert_eq!(cle.texte(1, &range).unwrap(), "Réseau : VLAN 10");
        // Autre note, ou autre champ : refusé.
        assert!(cle.texte(2, &range).is_err());
        assert!(cle.titre(1, &range).is_err());
        // Un tableau de même numéro n'ouvre pas le texte d'une note, ni l'inverse.
        assert!(cle.contenu_de_tableau(1, &range).is_err());
        let tableau = cle.contenu_de_tableau_scelle(1, "[]");
        assert_eq!(cle.contenu_de_tableau(1, &tableau).unwrap(), "[]");
        let erreur = cle.titre_de_tableau(17, &tableau).unwrap_err().to_string();
        assert!(erreur.starts_with("tableau :") && !erreur.contains("17"));
        assert!(cle.texte(1, &tableau).is_err());
        // Nonce aléatoire : deux chiffrements du même texte diffèrent.
        assert_ne!(range, cle.texte_scelle(1, "Réseau : VLAN 10"));
        // Autre clé, texte modifié, clair sans préfixe : refusés.
        assert!(CleNotes::depuis_octets([8; 32]).texte(1, &range).is_err());
        let mut abime = range.clone();
        abime.pop();
        assert!(cle.texte(1, &abime).is_err());
        assert!(cle.texte(1, "Réseau").is_err());
        // Vide reste vide.
        assert_eq!(cle.titre_scelle(1, ""), "");
        assert_eq!(cle.titre(1, "").unwrap(), "");
    }

    #[test]
    fn debug_ne_montre_pas_la_cle() {
        assert_eq!(
            format!("{:?}", CleNotes::depuis_octets([7; 32])),
            "CleNotes(…)"
        );
    }
}
