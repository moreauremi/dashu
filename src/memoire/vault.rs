//! Le vault, source de vérité des notes : un dossier de fichiers Markdown
//! qu'Obsidian ouvre tel quel.
//!
//! * `<vault>/<type>/<slug>.md` : les notes ; `<vault>/archives/<type>/<slug>.md` :
//!   les notes archivées.
//! * Écriture atomique : un fichier temporaire dans le **même dossier**, puis
//!   un renommage à la place de la note. Un arrêt brutal laisse l'ancienne
//!   version ou la nouvelle, jamais un fichier coupé. Rester dans le même
//!   dossier garde le renommage sur un même point de montage (piège EXDEV du
//!   bac à sable systemd, voir CLAUDE.md).
//! * Le balayage ne prend que les fichiers `.md` des sept dossiers de type
//!   (et de leurs pendants sous `archives/`) ; il ignore la racine,
//!   `.obsidian/`, les fichiers cachés (dont nos temporaires) et les liens
//!   symboliques.
//! * Aucune lecture ne suit un lien symbolique : un lien posé dans le vault
//!   (par erreur, ou par quelqu'un qui peut écrire dans le dossier) ne doit
//!   pas faire lire `/etc/passwd` ni un autre fichier du serveur. Chaque
//!   lecture vérifie que le chemin est un fichier ordinaire (`symlink_metadata`)
//!   et que son chemin réel reste sous la racine du vault.
//!
//! Ici aussi les règles d'écriture d'une note (limites, secrets) et la
//! conservation des clés inconnues de l'en-tête.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::modele::{
    CORPS_MAX, Frontmatter, NoteType, SLUG_MAX, TAG_LONGUEUR_MAX, TAGS_MAX, valid_slug,
};

/// Dossier des notes archivées, à la racine du vault.
pub const ARCHIVES: &str = "archives";

/// La révision d'un contenu : les 12 premiers caractères hexadécimaux de son
/// SHA-256.
pub fn revision(contenu: &[u8]) -> String {
    let mut hex = format!("{:x}", Sha256::digest(contenu));
    hex.truncate(12);
    hex
}

/// Un fichier de note trouvé par le balayage.
#[derive(Clone, Debug)]
pub struct Fichier {
    pub slug: String,
    pub note_type: NoteType,
    pub archived: bool,
    /// Relatif au vault, séparé par `/`.
    pub chemin: String,
    /// Date de modification, en nanosecondes depuis 1970.
    pub mtime: i64,
    pub taille: i64,
}

#[derive(Clone, Debug)]
pub struct Vault {
    racine: PathBuf,
}

impl Vault {
    pub fn new(racine: impl Into<PathBuf>) -> Self {
        Vault {
            racine: racine.into(),
        }
    }

    pub fn racine(&self) -> &Path {
        &self.racine
    }

    /// Chemin relatif d'une note : `type/slug.md` ou `archives/type/slug.md`.
    /// Le slug doit avoir été vérifié (`valid_slug`) : il devient un chemin.
    pub fn chemin_relatif(note_type: NoteType, slug: &str, archived: bool) -> String {
        debug_assert!(valid_slug(slug));
        if archived {
            format!("{ARCHIVES}/{}/{slug}.md", note_type.dossier())
        } else {
            format!("{}/{slug}.md", note_type.dossier())
        }
    }

    /// Le fichier d'un chemin relatif (`type/slug.md` ou
    /// `archives/type/slug.md`), `None` s'il n'a pas cette forme.
    pub fn fichier_de(chemin: &str, mtime: i64, taille: i64) -> Option<Fichier> {
        let parts: Vec<&str> = chemin.split('/').collect();
        let (archived, t, nom) = match parts.as_slice() {
            [t, nom] => (false, *t, *nom),
            [a, t, nom] if *a == ARCHIVES => (true, *t, *nom),
            _ => return None,
        };
        let note_type: NoteType = t.parse().ok()?;
        let slug = nom.strip_suffix(".md").filter(|s| valid_slug(s))?;
        Some(Fichier {
            slug: slug.to_string(),
            note_type,
            archived,
            chemin: chemin.to_string(),
            mtime,
            taille,
        })
    }

    /// Chemin absolu d'un chemin relatif du vault.
    pub fn absolu(&self, relatif: &str) -> PathBuf {
        let mut path = self.racine.clone();
        for part in relatif.split('/') {
            path.push(part);
        }
        path
    }

    /// Crée la racine et les sept dossiers de type.
    pub async fn preparer(&self) -> std::io::Result<()> {
        for t in NoteType::ALL {
            tokio::fs::create_dir_all(self.racine.join(t.dossier())).await?;
        }
        Ok(())
    }

    /// Refuse un chemin qui n'est pas un fichier ordinaire (un lien
    /// symbolique, un dossier…) ou dont le chemin réel sort du vault. Un
    /// fichier absent rend `NotFound`, comme une lecture ordinaire.
    pub async fn verifier_fichier(&self, path: &Path) -> std::io::Result<()> {
        let meta = tokio::fs::symlink_metadata(path).await?;
        if !meta.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "pas un fichier ordinaire (lien symbolique ?) : refusé",
            ));
        }
        self.verifier_sous_la_racine(path).await
    }

    /// Le chemin réel de `path` doit rester sous la racine réelle du vault.
    async fn verifier_sous_la_racine(&self, path: &Path) -> std::io::Result<()> {
        let racine = tokio::fs::canonicalize(&self.racine).await?;
        let reel = tokio::fs::canonicalize(path).await?;
        if reel.starts_with(&racine) {
            Ok(())
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "chemin hors du vault : refusé",
            ))
        }
    }

    /// Lit une note. Ne suit aucun lien symbolique (voir `verifier_fichier`).
    pub async fn lire(&self, relatif: &str) -> std::io::Result<String> {
        let path = self.absolu(relatif);
        self.verifier_fichier(&path).await?;
        tokio::fs::read_to_string(&path).await
    }

    /// Épingle (`vrai`) ou désépingle une note du vault : seule la clé
    /// `pinned` de l'en-tête change (écriture atomique, le reste de
    /// l'en-tête et le corps sont gardés, `updated` aussi). Rend `false` si la
    /// note était déjà dans cet état. C'est l'unique moyen d'épingler côté
    /// serveur : ni MCP ni l'API ne le permettent.
    pub async fn epingler(&self, slug: &str, epingler: bool) -> anyhow::Result<bool> {
        if !valid_slug(slug) {
            anyhow::bail!(
                "slug invalide « {slug} » : minuscules sans accent, chiffres et tirets, {SLUG_MAX} caractères au plus"
            );
        }
        let fichiers = self.lister().await?;
        let Some(fichier) = fichiers.iter().find(|f| f.slug == slug && !f.archived) else {
            if fichiers.iter().any(|f| f.slug == slug) {
                anyhow::bail!("« {slug} » est archivée : restaure-la d'abord");
            }
            anyhow::bail!("note inconnue : « {slug} »");
        };
        let contenu = self.lire(&fichier.chemin).await?;
        let (mut fm, corps) = Frontmatter::parse(&contenu)
            .map_err(|e| anyhow::anyhow!("en-tête illisible dans « {slug} » : {e}"))?;
        if fm.pinned == epingler {
            return Ok(false);
        }
        fm.pinned = epingler;
        let neuf = composer(&fm, &cles_inconnues(&contenu), corps);
        self.ecrire(&fichier.chemin, &neuf).await?;
        Ok(true)
    }

    /// Écrit le fichier atomiquement (temporaire dans le même dossier, puis
    /// renommage). Rend sa date de modification et sa taille.
    pub async fn ecrire(&self, relatif: &str, contenu: &str) -> std::io::Result<(i64, i64)> {
        let path = self.absolu(relatif);
        // Le dossier de destination ne doit pas être un lien qui sort du vault.
        if let Some(parent) = path.parent()
            && tokio::fs::try_exists(parent).await.unwrap_or(false)
        {
            self.verifier_sous_la_racine(parent).await?;
        }
        ecrire_atomique(&path, contenu.as_bytes()).await?;
        let meta = tokio::fs::metadata(&path).await?;
        Ok((mtime_ns(&meta), meta.len() as i64))
    }

    /// Déplace une note (archivage, restauration). Les deux chemins sont
    /// dans le vault, donc sur le même point de montage.
    pub async fn deplacer(&self, de: &str, vers: &str) -> std::io::Result<(i64, i64)> {
        let (de, vers) = (self.absolu(de), self.absolu(vers));
        if let Some(parent) = vers.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        if tokio::fs::try_exists(&vers).await? {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "un fichier occupe déjà la place",
            ));
        }
        tokio::fs::rename(&de, &vers).await?;
        let meta = tokio::fs::metadata(&vers).await?;
        Ok((mtime_ns(&meta), meta.len() as i64))
    }

    pub async fn supprimer(&self, relatif: &str) -> std::io::Result<()> {
        match tokio::fs::remove_file(self.absolu(relatif)).await {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    /// Les fichiers de note du vault (balayage). Un fichier dont le nom n'est
    /// pas un slug valable est ignoré, avec un avertissement.
    pub async fn lister(&self) -> std::io::Result<Vec<Fichier>> {
        let mut out = Vec::new();
        for archived in [false, true] {
            // Le dossier `archives` lui-même ne doit pas être un lien.
            if archived {
                match tokio::fs::symlink_metadata(self.racine.join(ARCHIVES)).await {
                    Ok(meta) if meta.is_dir() => {}
                    _ => continue,
                }
            }
            for t in NoteType::ALL {
                let mut dir = self.racine.clone();
                if archived {
                    dir.push(ARCHIVES);
                }
                dir.push(t.dossier());
                // Le dossier de type lui-même ne doit pas être un lien.
                match tokio::fs::symlink_metadata(&dir).await {
                    Ok(meta) if meta.is_dir() => {}
                    _ => continue,
                }
                if self.verifier_sous_la_racine(&dir).await.is_err() {
                    continue;
                }
                let mut entries = tokio::fs::read_dir(&dir).await?;
                while let Some(entry) = entries.next_entry().await? {
                    let name = entry.file_name();
                    let Some(name) = name.to_str() else { continue };
                    if name.starts_with('.') {
                        continue;
                    }
                    let Some(slug) = name.strip_suffix(".md") else {
                        continue;
                    };
                    // symlink_metadata : un lien symbolique n'est pas suivi.
                    let Ok(meta) = tokio::fs::symlink_metadata(entry.path()).await else {
                        continue;
                    };
                    if !meta.file_type().is_file() {
                        continue;
                    }
                    if !valid_slug(slug) {
                        tracing::warn!(
                            fichier = %entry.path().display(),
                            "nom de fichier ignoré : ce n'est pas un slug valable"
                        );
                        continue;
                    }
                    out.push(Fichier {
                        slug: slug.to_string(),
                        note_type: t,
                        archived,
                        chemin: Vault::chemin_relatif(t, slug, archived),
                        mtime: mtime_ns(&meta),
                        taille: meta.len() as i64,
                    });
                }
            }
        }
        out.sort_by(|a, b| a.chemin.cmp(&b.chemin));
        Ok(out)
    }

    /// Tous les fichiers ordinaires du vault (pour le zip), chemins relatifs
    /// séparés par `/`. Liens symboliques et temporaires exclus.
    pub async fn tous_les_fichiers(&self) -> std::io::Result<Vec<(String, PathBuf)>> {
        let mut out = Vec::new();
        let mut pile = vec![(String::new(), self.racine.clone())];
        while let Some((prefixe, dir)) = pile.pop() {
            let mut entries = match tokio::fs::read_dir(&dir).await {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            while let Some(entry) = entries.next_entry().await? {
                let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                let meta = tokio::fs::symlink_metadata(entry.path()).await?;
                let relatif = if prefixe.is_empty() {
                    name.clone()
                } else {
                    format!("{prefixe}/{name}")
                };
                if meta.is_dir() {
                    pile.push((relatif, entry.path()));
                } else if meta.file_type().is_file()
                    && !est_temporaire(&name)
                    && self.verifier_sous_la_racine(&entry.path()).await.is_ok()
                {
                    out.push((relatif, entry.path()));
                }
            }
        }
        out.sort();
        Ok(out)
    }
}

/// Date de modification d'un fichier, en nanosecondes depuis 1970.
pub fn mtime_ns(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as i64)
}

/// Nom de nos fichiers temporaires : caché, et sans l'extension `.md`.
fn est_temporaire(name: &str) -> bool {
    name.starts_with(".memoire-") && name.ends_with(".tmp")
}

/// Écrit `contenu` à `path` : d'abord dans un temporaire du même dossier,
/// forcé sur le disque, puis renommé à la place.
pub async fn ecrire_atomique(path: &Path, contenu: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    tokio::fs::create_dir_all(dir).await?;
    let nonce: u64 = rand::random();
    let tmp = dir.join(format!(".memoire-{nonce:016x}.tmp"));
    let result = async {
        let mut file = tokio::fs::File::create(&tmp).await?;
        tokio::io::AsyncWriteExt::write_all(&mut file, contenu).await?;
        file.sync_all().await?;
        drop(file);
        tokio::fs::rename(&tmp, path).await
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&tmp).await;
    }
    result
}

// ---------------------------------------------------------------------
// En-tête : clés inconnues
// ---------------------------------------------------------------------

const CLES_CONNUES: [&str; 6] = [
    "type",
    "description",
    "tags",
    "pinned",
    "created",
    "updated",
];

/// Les clés de l'en-tête que `Frontmatter` ne connaît pas (`aliases`,
/// `cssclasses`… ajoutées par Obsidian), avec leurs lignes de suite, telles
/// qu'écrites. Vide si le fichier n'a pas d'en-tête fermé.
pub fn cles_inconnues(contenu: &str) -> Vec<String> {
    let contenu = contenu.strip_prefix('\u{feff}').unwrap_or(contenu);
    let mut lines = contenu.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return Vec::new();
    }
    let mut header = Vec::new();
    let mut ferme = false;
    for line in lines {
        if line.trim_end() == "---" {
            ferme = true;
            break;
        }
        header.push(line);
    }
    if !ferme {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut garder = false;
    for line in header {
        let suite = line.starts_with(char::is_whitespace) || line.starts_with('-');
        if suite {
            if garder {
                out.push(line.to_string());
            }
            continue;
        }
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            garder = false;
            continue;
        }
        let cle = line.split_once(':').map(|(k, _)| k.trim());
        garder = matches!(cle, Some(k) if !k.is_empty() && !CLES_CONNUES.contains(&k));
        if garder {
            out.push(line.to_string());
        }
    }
    out
}

/// Le fichier complet : l'en-tête (six clés, puis les clés inconnues
/// gardées), puis le corps.
pub fn composer(fm: &Frontmatter, extra: &[String], body: &str) -> String {
    let yaml = fm.to_yaml();
    let mut out = String::with_capacity(yaml.len() + body.len() + 64);
    let sans_fin = yaml.strip_suffix("---\n").unwrap_or(&yaml);
    out.push_str(sans_fin);
    for line in extra {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str("---\n");
    out.push_str(body);
    out
}

// ---------------------------------------------------------------------
// Règles d'écriture
// ---------------------------------------------------------------------

/// Vrai si le texte ressemble à un secret : `dashu_` ou `mem_` suivis d'au
/// moins 16 caractères hexadécimaux, `-----BEGIN` (clé PEM), `sk-ant-` (clé
/// d'API Anthropic).
pub fn ressemble_a_un_secret(text: &str) -> bool {
    if text.contains("-----BEGIN") || text.contains("sk-ant-") {
        return true;
    }
    ["dashu_", "mem_"].iter().any(|prefix| {
        text.match_indices(prefix).any(|(i, _)| {
            text[i + prefix.len()..]
                .bytes()
                .take_while(u8::is_ascii_hexdigit)
                .count()
                >= 16
        })
    })
}

/// Un tag valable : minuscules (accents permis), chiffres et tirets,
/// `TAG_LONGUEUR_MAX` caractères au plus.
pub fn tag_valide(tag: &str) -> bool {
    let n = tag.chars().count();
    n > 0
        && n <= TAG_LONGUEUR_MAX
        && tag
            .chars()
            .all(|c| c.is_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Les règles qu'une note doit suivre pour être écrite par le service.
/// Message en français, pour Claude.
pub fn valider(slug: &str, fm: &Frontmatter, body: &str) -> Result<(), String> {
    if !valid_slug(slug) {
        return Err(format!(
            "slug invalide « {slug} » : minuscules sans accent, chiffres et tirets, 64 caractères au plus"
        ));
    }
    fm.valider()?;
    if body.chars().count() > CORPS_MAX {
        return Err(format!("le corps dépasse {CORPS_MAX} caractères"));
    }
    if fm.tags.len() > TAGS_MAX {
        return Err(format!("{TAGS_MAX} tags au plus"));
    }
    if let Some(tag) = fm.tags.iter().find(|t| !tag_valide(t)) {
        return Err(format!(
            "tag invalide « {tag} » : minuscules, chiffres et tirets, {TAG_LONGUEUR_MAX} caractères au plus"
        ));
    }
    if ressemble_a_un_secret(body)
        || ressemble_a_un_secret(&fm.description)
        || fm.tags.iter().any(|t| ressemble_a_un_secret(t))
    {
        return Err(
            "contenu refusé : il ressemble à un secret (jeton, clé). Rien n'est écrit ; retire-le de la note"
                .into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets() {
        assert!(ressemble_a_un_secret("jeton mem_0123456789abcdef0123"));
        assert!(ressemble_a_un_secret("dashu_0123456789ABCDEF"));
        assert!(ressemble_a_un_secret("-----BEGIN OPENSSH PRIVATE KEY-----"));
        assert!(ressemble_a_un_secret("clé sk-ant-api03-xyz"));
        assert!(!ressemble_a_un_secret("mem_court abc"));
        assert!(!ressemble_a_un_secret("le préfixe mem_ et dashu_ seuls"));
    }

    #[test]
    fn cles_inconnues_gardees() {
        let text = "---\ntype: user\naliases:\n  - a\n  - b\ntags:\n  - x\ncssclasses: [w]\n# commentaire\ndescription: d\n---\ncorps\n";
        assert_eq!(
            cles_inconnues(text),
            vec!["aliases:", "  - a", "  - b", "cssclasses: [w]"]
        );
        let (fm, body) = Frontmatter::parse(text).unwrap();
        let out = composer(&fm, &cles_inconnues(text), body);
        assert!(out.contains("aliases:\n  - a\n  - b\ncssclasses: [w]\n---\ncorps\n"));
        let (back, body2) = Frontmatter::parse(&out).unwrap();
        assert_eq!(back, fm);
        assert_eq!(body2, "corps\n");
    }

    #[test]
    fn tags() {
        assert!(tag_valide("règles"));
        assert!(tag_valide("a-1"));
        assert!(!tag_valide("A"));
        assert!(!tag_valide("a b"));
        assert!(!tag_valide(&"a".repeat(33)));
    }
}
