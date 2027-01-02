//! Prépare les fichiers statiques embarqués dans le binaire.
//!
//! Pour chaque fichier de `static/` :
//!   1. on calcule une empreinte de son contenu,
//!   2. on l'insère dans le nom (`css/app.css` -> `css/app.3fa91c20d4.css`),
//!   3. on compresse les textes (JavaScript, CSS, SVG…) en gzip et en brotli,
//!   4. on génère `assets.rs`, une table que `src/assets.rs` inclut.
//!
//! Le nom changeant dès que le contenu change, le navigateur peut garder ces
//! fichiers en cache un an sans jamais servir une vieille version.
//!
//! On génère aussi `grid.css`, les classes de placement de l'emploi du temps :
//! la Content-Security-Policy interdit les attributs `style`, donc la position
//! d'un cours dans la grille passe par des classes (`gs24` = commence à la
//! 24e tranche de 5 minutes) plutôt que par un `style="top: …"`.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let static_dir = manifest.join("static");

    println!("cargo:rerun-if-changed=static");
    // sqlx::migrate!() lit ce dossier à la compilation.
    println!("cargo:rerun-if-changed=migrations");
    // Idem pour l'index de la mémoire de Claude (`dashu memoire`).
    println!("cargo:rerun-if-changed=migrations_memoire");

    // Commit dont le binaire est issu, affiché par `dashu version`. La CI le
    // fournit, comme dashu-update quand il compile ; « inconnu » sinon.
    println!("cargo:rerun-if-env-changed=DASHU_COMMIT");
    let commit = env::var("DASHU_COMMIT")
        .ok()
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| "inconnu".into());
    println!("cargo:rustc-env=DASHU_COMMIT={commit}");

    let grid = grid_css();
    fs::write(out.join("grid.css"), &grid).unwrap();

    let mut files = Vec::new();
    walk(&static_dir, &static_dir, &mut files);
    files.sort();

    // Les CSS et le manifeste de l'app passent en dernier : ils référencent
    // polices et images, dont il faut d'abord connaître le nom avec empreinte.
    let (css, others): (Vec<_>, Vec<_>) = files
        .into_iter()
        .partition(|(p, _)| p.ends_with(".css") || p.ends_with(".webmanifest"));

    let mut entries: Vec<(String, String, PathBuf)> = Vec::new();
    for (logical, path) in others {
        let bytes = fs::read(&path).unwrap();
        entries.push((logical.clone(), hashed_name(&logical, &bytes), path));
    }
    for (logical, path) in css {
        let mut text = fs::read_to_string(&path).unwrap();
        for (other, hashed, _) in &entries {
            text = text.replace(&format!("/static/{other}"), &format!("/static/{hashed}"));
        }
        if logical == "css/app.css" {
            text.push_str(&grid);
        }
        if logical.ends_with(".css") {
            text = minify_css(&text);
        }
        let processed = out.join(logical.replace('/', "_"));
        fs::write(&processed, &text).unwrap();
        entries.push((
            logical.clone(),
            hashed_name(&logical, text.as_bytes()),
            processed,
        ));
    }
    entries.sort();

    let mut code = String::from("pub static ASSETS: &[Asset] = &[\n");
    for (logical, hashed, path) in &entries {
        let text = [".js", ".css", ".svg", ".webmanifest"]
            .iter()
            .any(|ext| logical.ends_with(ext));
        let (path, br) = if text {
            let plain = fs::read(path).unwrap();
            let name = logical.replace('/', "_");
            let gz = out.join(format!("{name}.gz"));
            let mut encoder =
                flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
            encoder.write_all(&plain).unwrap();
            fs::write(&gz, encoder.finish().unwrap()).unwrap();
            let br = out.join(format!("{name}.br"));
            fs::write(&br, brotli(&plain)).unwrap();
            (gz, format!("include_bytes!({:?})", br.to_str().unwrap()))
        } else {
            (path.clone(), "&[]".to_string())
        };
        writeln!(
            code,
            "    Asset {{ path: {logical:?}, url: {url:?}, mime: {mime:?}, gzip: {text}, br: {br}, bytes: include_bytes!({file:?}) }},",
            url = format!("/static/{hashed}"),
            mime = mime(logical),
            file = path.to_str().unwrap(),
        )
        .unwrap();
    }
    code.push_str("];\n");
    fs::write(out.join("assets.rs"), code).unwrap();
}

/// Brotli qualité 11 en release : lent (secondes pour les gros fichiers), mais
/// fait une seule fois à la compilation ; le serveur ne compresse rien. Les
/// compilations de débogage et d'essais se contentent de la qualité 5.
fn brotli(bytes: &[u8]) -> Vec<u8> {
    let release = env::var("PROFILE").is_ok_and(|p| p == "release");
    let params = brotli::enc::BrotliEncoderParams {
        quality: if release { 11 } else { 5 },
        ..Default::default()
    };
    let mut out = Vec::new();
    brotli::BrotliCompress(&mut &bytes[..], &mut out, &params).unwrap();
    out
}

fn walk(root: &Path, dir: &Path, files: &mut Vec<(String, PathBuf)>) {
    let Ok(read) = fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(root, &path, files);
        } else {
            let logical = path
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            files.push((logical, path));
        }
    }
}

/// Retire commentaires et espaces inutiles d'un CSS (le source reste lisible
/// dans `static/`, seul le binaire embarque la version serrée). Les chaînes et
/// les `url(…)` sans guillemets sont recopiés tels quels. Une espace n'est
/// retirée qu'autour de `{ } ; , > :`  (jamais avant `:` : `a :hover` n'est pas
/// `a:hover`) ; ailleurs elle compte (`calc(1px + 2px)`, `a b`).
fn minify_css(css: &str) -> String {
    let chars: Vec<char> = css.chars().collect();
    let mut out = String::with_capacity(css.len() / 2);
    let mut pending = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // Texte à recopier tel quel : (début, fin exclue).
        let verbatim = match c {
            '/' if chars.get(i + 1) == Some(&'*') => {
                let end = (i + 2..chars.len().saturating_sub(1))
                    .find(|&j| chars[j] == '*' && chars[j + 1] == '/')
                    .map_or(chars.len(), |j| j + 2);
                pending = true;
                i = end;
                continue;
            }
            c if c.is_whitespace() => {
                pending = true;
                i += 1;
                continue;
            }
            '"' | '\'' => {
                let mut j = i + 1;
                while j < chars.len() && chars[j] != c {
                    j += if chars[j] == '\\' { 2 } else { 1 };
                }
                (i, (j + 1).min(chars.len()))
            }
            '\\' => (i, (i + 2).min(chars.len())),
            'u' if chars[i..].starts_with(&['u', 'r', 'l', '('])
                && !matches!(chars.get(i + 4), Some('"' | '\'')) =>
            {
                let end = (i..chars.len())
                    .find(|&j| chars[j] == ')')
                    .map_or(chars.len(), |j| j + 1);
                (i, end)
            }
            _ => (i, i + 1),
        };
        let piece: String = chars[verbatim.0..verbatim.1].iter().collect();
        if pending {
            let before = out.chars().next_back();
            if before.is_some_and(|b| !"{};,:>".contains(b)) && !"{};,>".contains(c) {
                out.push(' ');
            }
            pending = false;
        }
        out.push_str(&piece);
        i = verbatim.1;
    }
    out
}

/// `css/app.css` + contenu -> `css/app.3fa91c20d4.css`
fn hashed_name(logical: &str, bytes: &[u8]) -> String {
    // FNV-1a 64 bits : pas besoin d'un hachage cryptographique pour une empreinte de cache.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let fingerprint = &format!("{hash:016x}")[..10];
    match logical.rsplit_once('.') {
        Some((stem, ext)) => format!("{stem}.{fingerprint}.{ext}"),
        None => format!("{logical}.{fingerprint}"),
    }
}

fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        "woff2" => "font/woff2",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "webmanifest" => "application/manifest+json",
        _ => "application/octet-stream",
    }
}

/// Classes de placement de l'emploi du temps. Une journée est une grille CSS
/// dont chaque rangée vaut 5 minutes (288 rangées pour 24 h).
fn grid_css() -> String {
    let mut css =
        String::from("\n/* --- Grille de l'emploi du temps : généré par build.rs --- */\n");
    // Nombre d'heures affichées -> nombre de rangées.
    for hours in 1..=24 {
        writeln!(
            css,
            ".tgh{hours}{{grid-template-rows:repeat({},var(--slot))}}",
            hours * 12
        )
        .unwrap();
    }
    // Début et fin d'un événement, en tranches de 5 minutes depuis le haut de la grille.
    for slot in 0..=288 {
        writeln!(css, ".gs{slot}{{grid-row-start:{}}}", slot + 1).unwrap();
        writeln!(css, ".ge{slot}{{grid-row-end:{}}}", slot + 1).unwrap();
    }
    css
}
