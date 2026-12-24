//! Garde des requêtes qui touchent la table `files`. L'accès se décide dans
//! `src/files/acces.rs` ; ce que le compilateur ne voit pas (une liste, un nom
//! ou un compte rendus par une autre requête) est relu à la main et inscrit,
//! avec sa raison, dans `tests/requetes_fichiers.txt`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use sha2::{Digest, Sha256};

/// Une requête ajoutée, retirée ou modifiée fait échouer ce test, qui donne
/// les lignes à recopier. Il lit le texte des sources : rien à régénérer, et
/// une requête sans macro compte comme les autres.
#[test]
fn garde_des_requetes_sur_les_fichiers() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = BTreeMap::new();
    let mut dirs = vec![root.join("src")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let source = std::fs::read_to_string(&path).unwrap();
                let rel = path.strip_prefix(root).unwrap().display().to_string();
                for sql in textes(&source).into_iter().filter(|t| touche_files(t)) {
                    found.insert(format!("{rel} {}", empreinte(&sql)), sql);
                }
            }
        }
    }
    let listed_text = std::fs::read_to_string(root.join("tests/requetes_fichiers.txt")).unwrap();
    let mut listed = BTreeSet::new();
    for line in listed_text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
    {
        let (key, reason) = line
            .split_once(" : ")
            .unwrap_or_else(|| panic!("ligne sans « : raison » : {line}"));
        assert!(!reason.trim().is_empty(), "raison vide : {line}");
        listed.insert(key.trim().to_string());
    }
    let missing: Vec<String> = found
        .iter()
        .filter(|(key, _)| !listed.contains(*key))
        .map(|(key, sql)| format!("{key} : <raison>\n      {sql}"))
        .collect();
    let stale: Vec<&String> = listed.iter().filter(|k| !found.contains_key(*k)).collect();
    assert!(
        missing.is_empty() && stale.is_empty(),
        "tests/requetes_fichiers.txt n'est plus à jour.\n\
         À ajouter (lire la requête, dire pourquoi personne n'y voit le fichier d'un autre) :\n{}\n\
         À retirer : {stale:#?}",
        missing.join("\n")
    );
}

/// Les textes entre guillemets d'une source Rust, `r#"…"#` compris, espaces
/// réduits (un retour à la ligne ne change pas l'empreinte).
fn textes(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = source;
    while let Some(c) = rest.chars().next() {
        let (text, len) = if rest.starts_with("//") {
            (None, rest.find('\n').unwrap_or(rest.len()))
        } else if let Some(hashes) = brut(rest) {
            let open = 2 + hashes;
            let close = format!("\"{}", "#".repeat(hashes));
            let end = open + rest[open..].find(&close).expect("texte brut fermé");
            (Some(&rest[open..end]), end + close.len())
        } else if c == '"' {
            let mut escaped = false;
            let len = rest[1..]
                .find(|c| {
                    let closes = c == '"' && !escaped;
                    escaped = c == '\\' && !escaped;
                    closes
                })
                .expect("texte fermé");
            (Some(&rest[1..1 + len]), len + 2)
        } else if rest.starts_with("'\"'") {
            (None, 3)
        } else if rest.starts_with("'\\") {
            // La fermeture vient après le caractère échappé.
            (None, 4 + rest[3..].find('\'').expect("caractère fermé"))
        } else {
            (None, c.len_utf8())
        };
        if let Some(text) = text {
            out.push(text.split_whitespace().collect::<Vec<_>>().join(" "));
        }
        rest = &rest[len..];
    }
    out
}

/// Nombre de `#` si un texte brut (`r"…"`, `r#"…"#`) commence ici.
fn brut(rest: &str) -> Option<usize> {
    let after = rest.strip_prefix('r')?;
    let quoted = after.trim_start_matches('#');
    quoted
        .starts_with('"')
        .then_some(after.len() - quoted.len())
}

/// `FROM files`, `JOIN files`, `INTO files`, `UPDATE files`, ou `files` dans
/// une liste de tables.
fn touche_files(sql: &str) -> bool {
    let words: Vec<String> = sql.split(' ').map(str::to_lowercase).collect();
    words.windows(2).any(|w| {
        (matches!(w[0].as_str(), "from" | "join" | "into" | "update") || w[0].ends_with(','))
            && w[1].trim_end_matches([')', ',', ';']) == "files"
    })
}

fn empreinte(sql: &str) -> String {
    let hash = format!("{:x}", Sha256::digest(sql.as_bytes()));
    hash[..12].to_string()
}

#[test]
fn la_garde_lit_les_textes_des_sources() {
    let source = r##"
        // "SELECT 1 FROM files" en commentaire
        let a = '"'; let b = '\''; let c: &'static str = "dit \"non\"";
        query("SELECT id
                 FROM files WHERE id = ?");
        query!(r#"SELECT id AS "id!" FROM notes, files"#);
        for r in rows {}
    "##;
    let textes = textes(source);
    assert_eq!(
        textes,
        [
            "dit \\\"non\\\"",
            "SELECT id FROM files WHERE id = ?",
            "SELECT id AS \"id!\" FROM notes, files",
        ]
    );
    assert_eq!(textes.iter().filter(|t| touche_files(t)).count(), 2);
    assert!(touche_files("(SELECT max(x) FROM files)"));
    assert!(!touche_files("SELECT 1 FROM files_fts"));
}
