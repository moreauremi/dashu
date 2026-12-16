//! Mémoire de Claude, étape 1 (SPEC, « Mémoire de Claude ») : le vault et
//! son index. Chaque test monte le vrai service sur des dossiers neufs.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use dashu::memoire::index;
use dashu::memoire::modele::{Frontmatter, NoteType, Scope};
use dashu::memoire::serveur::{Service, ServiceConfig};
use serde_json::{Value, json};
use tower::ServiceExt;

// ---------------------------------------------------------------------
// Banc d'essai
// ---------------------------------------------------------------------

struct Mem {
    dir: PathBuf,
    config: ServiceConfig,
    service: Arc<Service>,
    router: Router,
    jeton: String,
}

impl Drop for Mem {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn dossier_neuf() -> PathBuf {
    let n: u64 = rand::random();
    let dir = std::env::temp_dir().join(format!("memoire-test-{n:016x}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn config(dir: &Path) -> ServiceConfig {
    let mut config = ServiceConfig::new(
        format!("sqlite://{}", dir.join("index.db").display()),
        dir.join("vault"),
        dir.join("runs"),
    );
    config.taches_de_fond = false;
    config.rafale = 100_000;
    config
}

impl Mem {
    async fn new() -> Mem {
        Mem::avec(|_| {}).await
    }

    async fn avec(regler: impl FnOnce(&mut ServiceConfig)) -> Mem {
        let dir = dossier_neuf();
        let mut config = config(&dir);
        regler(&mut config);
        let service = Service::ouvrir(config.clone()).await.unwrap();
        if config.taches_de_fond {
            service.lancer_taches_de_fond();
        }
        let router = service.router();
        let jeton = index::creer_jeton(&service.principal.pool, "claude", Scope::Ecriture, 0)
            .await
            .unwrap();
        Mem {
            dir,
            config,
            service,
            router,
            jeton,
        }
    }

    fn vault(&self) -> PathBuf {
        self.dir.join("vault")
    }

    async fn requete(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, String) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.jeton));
        let body = match body {
            Some(v) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        let response = self
            .router
            .clone()
            .oneshot(req.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn get_json(&self, path: &str) -> (StatusCode, Value) {
        let (status, text) = self.requete(Method::GET, path, None).await;
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// Appel d'un outil MCP : le résultat (`content`, `isError`).
    async fn outil(&self, name: &str, arguments: Value) -> Value {
        let (status, text) = self
            .requete(
                Method::POST,
                "/mcp",
                Some(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                             "params": { "name": name, "arguments": arguments } })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{text}");
        let v: Value = serde_json::from_str(&text).unwrap();
        v["result"].clone()
    }

    async fn ok(&self, name: &str, arguments: Value) -> String {
        let r = self.outil(name, arguments).await;
        assert_eq!(r["isError"], false, "{r}");
        r["content"][0]["text"].as_str().unwrap().to_string()
    }

    async fn refus(&self, name: &str, arguments: Value) -> String {
        let r = self.outil(name, arguments).await;
        assert_eq!(r["isError"], true, "{r}");
        r["content"][0]["text"].as_str().unwrap().to_string()
    }

    async fn ecrire(&self, slug: &str, t: &str, description: &str, body: &str) -> String {
        self.ok(
            "ecrire",
            json!({ "slug": slug, "type": t, "description": description, "body": body }),
        )
        .await
    }

    async fn revision(&self, slug: &str) -> String {
        let (status, note) = self.get_json(&format!("/api/notes/{slug}")).await;
        assert_eq!(status, StatusCode::OK);
        note["revision"].as_str().unwrap().to_string()
    }

    /// Les slugs rendus par `chercher`, dans l'ordre.
    async fn chercher(&self, arguments: Value) -> Vec<String> {
        let text = self.ok("chercher", arguments).await;
        if text == "Aucune note." {
            return Vec::new();
        }
        text.lines()
            .filter(|l| l.starts_with("- ["))
            .map(|l| l.split(' ').nth(2).unwrap().to_string())
            .collect()
    }
}

/// Tous les fichiers ordinaires sous un dossier, chemins relatifs.
fn fichiers(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut pile = vec![root.to_path_buf()];
    while let Some(dir) = pile.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                pile.push(p);
            } else {
                out.push(
                    p.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    out.sort();
    out
}

// ---------------------------------------------------------------------
// Critères de l'étape 1
// ---------------------------------------------------------------------

#[tokio::test]
async fn ecrire_cree_le_fichier_avec_son_entete() {
    let m = Mem::new().await;
    let text = m
        .ecrire(
            "changement-de-compte",
            "decision",
            "Le changement de compte Claude se fait toujours à la main",
            "# Changement de compte\n\nLe gardien prévient. Voir [[gardien-quota]].\n",
        )
        .await;
    assert!(
        text.starts_with("Écrite : changement-de-compte (révision "),
        "{text}"
    );

    let path = m.vault().join("decision").join("changement-de-compte.md");
    let contenu = std::fs::read_to_string(&path).unwrap();
    assert!(
        contenu.starts_with("---\ntype: decision\ndescription: "),
        "{contenu}"
    );
    for cle in ["tags: []", "pinned: false", "created: 20", "updated: 20"] {
        assert!(contenu.contains(cle), "{cle} absent : {contenu}");
    }
    let (fm, body) = Frontmatter::parse(&contenu).unwrap();
    assert_eq!(fm.note_type, NoteType::Decision);
    assert!(body.starts_with("# Changement de compte\n"));
    // La révision donnée est l'empreinte du fichier.
    assert!(text.contains(&dashu::memoire::vault::revision(contenu.as_bytes())));
    // Le titre vient du premier `# `.
    let (_, note) = m.get_json("/api/notes/changement-de-compte").await;
    assert_eq!(note["title"], "Changement de compte");
}

#[tokio::test]
async fn refus_sans_rien_ecrire() {
    let m = Mem::new().await;
    m.ecrire("prise", "user", "Une note", "corps\n").await;
    let avant = fichiers(&m.vault());

    let base = json!({ "slug": "neuve", "type": "user", "description": "d", "body": "x" });
    let cas: Vec<(&str, Value)> = vec![
        ("slug", json!("Pas Valide")),
        ("slug", json!("a--b")),
        ("slug", json!("prise")),
        ("type", json!("inconnu")),
        ("description", json!("")),
        ("description", json!("a".repeat(201))),
        ("body", json!("a".repeat(100_001))),
        (
            "tags",
            json!((0..21).map(|i| format!("t{i}")).collect::<Vec<_>>()),
        ),
        ("tags", json!(["Majuscule"])),
    ];
    for (cle, valeur) in cas {
        let mut args = base.clone();
        args[cle] = valeur;
        let message = m.refus("ecrire", args).await;
        assert!(!message.is_empty());
    }
    // 200 caractères (accentués) et 20 tags passent.
    m.ok(
        "ecrire",
        json!({ "slug": "limites", "type": "user", "description": "é".repeat(200),
                "body": "a".repeat(100_000), "tags": (0..20).map(|i| format!("t{i}")).collect::<Vec<_>>() }),
    )
    .await;
    let apres = fichiers(&m.vault());
    assert_eq!(apres.len(), avant.len() + 1);
    assert!(apres.contains(&"user/limites.md".to_string()));
    // Un slug pris par une autre note, pour un renommage.
    let rev = m.revision("limites").await;
    let message = m
        .refus(
            "modifier",
            json!({ "slug": "limites", "revision": rev, "new_slug": "prise" }),
        )
        .await;
    assert!(message.contains("pris"), "{message}");
    assert!(m.vault().join("user/limites.md").exists());
}

#[tokio::test]
async fn ecriture_atomique_et_temporaires_ignores() {
    let m = Mem::new().await;
    m.ecrire("atome", "project", "Avant", "ancienne version\n")
        .await;
    let path = m.vault().join("project").join("atome.md");
    let ancienne = std::fs::read_to_string(&path).unwrap();

    // Une écriture coupée avant le renommage : le temporaire reste à côté,
    // à moitié écrit. Le fichier de la note n'a pas bougé.
    let tmp = m
        .vault()
        .join("project")
        .join(".memoire-00000000deadbeef.tmp");
    std::fs::write(
        &tmp,
        "---\ntype: project\ndescription: coupée\n---\nmotcoupe",
    )
    .unwrap();
    m.service.balayer().await.unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), ancienne);
    assert!(m.chercher(json!({ "query": "motcoupe" })).await.is_empty());
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM notes")
        .fetch_one(&m.service.principal.pool)
        .await
        .unwrap();
    assert_eq!(n, 1);

    // L'écriture suivante remplace le fichier d'un coup ; le temporaire de
    // l'écriture réussie ne traîne pas.
    let rev = m.revision("atome").await;
    m.ok(
        "modifier",
        json!({ "slug": "atome", "revision": rev, "append": "suite" }),
    )
    .await;
    let restes: Vec<String> = fichiers(&m.vault().join("project"))
        .into_iter()
        .filter(|f| f.ends_with(".tmp"))
        .collect();
    assert_eq!(restes, vec![".memoire-00000000deadbeef.tmp"]);
    assert!(std::fs::read_to_string(&path).unwrap().contains("suite"));

    // La fonction elle-même : temporaire dans le même dossier, puis renommage.
    let cible = m.vault().join("index").join("direct.md");
    dashu::memoire::vault::ecrire_atomique(&cible, b"contenu")
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(&cible).unwrap(), "contenu");
    assert_eq!(fichiers(&m.vault().join("index")), vec!["direct.md"]);
}

/// Attend que `condition` soit vraie (balayage en tâche de fond).
async fn attendre<F, Fut>(mut condition: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..100 {
        if condition().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("la condition n'est pas devenue vraie à temps");
}

#[tokio::test]
async fn modifications_hors_du_service_reindexees() {
    // Le balayage périodique, accéléré (30 s en service).
    let m = Mem::avec(|c| {
        c.rescan = Duration::from_millis(200);
        c.taches_de_fond = true;
    })
    .await;
    m.ecrire("cible", "reference", "La cible", "# Cible\n")
        .await;
    m.ecrire("a-supprimer", "journal", "Partira", "corps\n")
        .await;
    m.ecrire("a-changer", "project", "Changera", "ancien\n")
        .await;

    // Ajout, modification et suppression faits « dans Obsidian ».
    std::fs::write(
        m.vault().join("feedback").join("ajoutee.md"),
        "---\ntype: feedback\ndescription: Ajoutée à la main\naliases:\n  - autre-nom\n---\n# Ajoutée\n\nmotexterne, voir [[cible]].\n",
    )
    .unwrap();
    std::fs::write(
        m.vault().join("project").join("a-changer.md"),
        "---\ntype: project\ndescription: Changée\n---\nnouveaumot [[cible]]\n",
    )
    .unwrap();
    std::fs::remove_file(m.vault().join("journal").join("a-supprimer.md")).unwrap();
    // Ignorés : `.obsidian/`, la racine, un dossier hors type.
    std::fs::create_dir_all(m.vault().join(".obsidian")).unwrap();
    std::fs::write(
        m.vault().join(".obsidian").join("cache.md"),
        "---\ntype: user\ndescription: x\n---\nmotobsidian\n",
    )
    .unwrap();
    std::fs::write(
        m.vault().join("racine.md"),
        "---\ntype: user\ndescription: x\n---\nmotracine\n",
    )
    .unwrap();

    attendre(|| async {
        m.chercher(json!({ "query": "motexterne" })).await == vec!["ajoutee"]
            && m.chercher(json!({ "query": "nouveaumot" })).await == vec!["a-changer"]
            && index::note(&m.service.principal.pool, "a-supprimer")
                .await
                .unwrap()
                .is_none()
    })
    .await;
    assert!(
        m.chercher(json!({ "query": "motobsidian" }))
            .await
            .is_empty()
    );
    assert!(m.chercher(json!({ "query": "motracine" })).await.is_empty());
    // Liens et rétroliens suivent.
    let (_, cible) = m.get_json("/api/notes/cible").await;
    let retro: Vec<&str> = cible["retroliens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["slug"].as_str().unwrap())
        .collect();
    assert_eq!(retro, vec!["a-changer", "ajoutee"]);

    // Un lien symbolique est ignoré (si le système permet d'en créer).
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            m.vault().join("reference").join("cible.md"),
            m.vault().join("user").join("lien.md"),
        )
        .unwrap();
        m.service.balayer().await.unwrap();
        assert!(
            index::note(&m.service.principal.pool, "lien")
                .await
                .unwrap()
                .is_none()
        );
    }

    // Les clés inconnues de l'en-tête survivent à une réécriture.
    let rev = m.revision("ajoutee").await;
    m.ok(
        "modifier",
        json!({ "slug": "ajoutee", "revision": rev, "description": "Nouvelle description" }),
    )
    .await;
    let contenu = std::fs::read_to_string(m.vault().join("feedback").join("ajoutee.md")).unwrap();
    assert!(contenu.contains("aliases:\n  - autre-nom\n"), "{contenu}");
    assert!(contenu.contains("description: Nouvelle description"));

    // Un en-tête illisible est indexé quand même.
    std::fs::write(
        m.vault().join("user").join("sans-entete.md"),
        "motsansentete\n",
    )
    .unwrap();
    attendre(|| async {
        m.chercher(json!({ "query": "motsansentete" })).await == vec!["sans-entete"]
    })
    .await;
}

#[tokio::test]
async fn revision_perimee_refusee() {
    let m = Mem::new().await;
    m.ecrire("perimee", "project", "Une note", "version 1\n")
        .await;
    let rev = m.revision("perimee").await;
    let path = m.vault().join("project").join("perimee.md");
    // Changée hors du service, pas encore balayée.
    let externe = "---\ntype: project\ndescription: Une note\n---\nversion externe\n";
    std::fs::write(&path, externe).unwrap();

    let message = m
        .refus(
            "modifier",
            json!({ "slug": "perimee", "revision": rev, "append": "ajout" }),
        )
        .await;
    assert!(message.contains("révision périmée"), "{message}");
    let message = m
        .refus(
            "ecrire",
            json!({ "slug": "perimee", "type": "project", "description": "d", "body": "x", "revision": rev }),
        )
        .await;
    assert!(message.contains("révision périmée"), "{message}");
    // Sans révision, une note existante n'est pas remplacée.
    m.refus(
        "ecrire",
        json!({ "slug": "perimee", "type": "project", "description": "d", "body": "x" }),
    )
    .await;
    assert_eq!(std::fs::read_to_string(&path).unwrap(), externe);

    // Avec la révision du fichier, ça passe.
    let bonne = dashu::memoire::vault::revision(externe.as_bytes());
    m.ok(
        "modifier",
        json!({ "slug": "perimee", "revision": bonne, "append": "ajout" }),
    )
    .await;
}

#[tokio::test]
async fn liens_wiki() {
    let m = Mem::new().await;
    m.ecrire("b", "reference", "B", "# B\n").await;
    m.ecrire(
        "a",
        "reference",
        "A",
        "[[b]], [[c|libellé]], [[d#Un titre]], [[Note Absente]]\n\n```\n[[dans-le-code]]\n```\n\n`[[en-ligne]]`\n",
    )
    .await;
    let (_, a) = m.get_json("/api/notes/a").await;
    let liens: Vec<(String, bool)> = a["liens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["slug"].as_str().unwrap().to_string(),
                l["existe"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        liens,
        vec![
            ("b".into(), true),
            ("c".into(), false),
            ("d".into(), false),
            ("note-absente".into(), false),
        ]
    );
    let lu = m.ok("lire", json!({ "slugs": ["a"] })).await;
    assert!(
        lu.contains("Liens : b, c (manquant), d (manquant), note-absente (manquant)"),
        "{lu}"
    );
    let lu = m.ok("lire", json!({ "slugs": ["b"] })).await;
    assert!(lu.contains("Rétroliens : a"), "{lu}");
    // Le graphe garde les liens manquants.
    let (_, g) = m.get_json("/api/graphe").await;
    assert!(g["aretes"].as_array().unwrap().contains(&json!(["a", "c"])));
}

#[tokio::test]
async fn recherche_accents_poids_et_repli() {
    let m = Mem::new().await;
    m.ecrire(
        "choix",
        "decision",
        "Un choix",
        "Une décision importante.\n",
    )
    .await;
    m.ecrire(
        "dans-le-corps",
        "journal",
        "Rien",
        "On parle de routage ici.\n",
    )
    .await;
    m.ecrire("routage", "reference", "Grille", "Rien d'autre.\n")
        .await;
    m.ecrire(
        "titre-seul",
        "reference",
        "Autre",
        "# Routage des modèles\n",
    )
    .await;
    m.ecrire("deux-mots", "reference", "Pomme et poire", "pomme poire\n")
        .await;
    m.ecrire("un-mot", "reference", "Pomme seule", "pomme\n")
        .await;

    // « decision » trouve « décision ».
    assert_eq!(
        m.chercher(json!({ "query": "decision" })).await,
        vec!["choix"]
    );
    // Slug et titre avant le corps.
    let r = m.chercher(json!({ "query": "routage" })).await;
    assert_eq!(r.len(), 3);
    assert_eq!(r[2], "dans-le-corps", "{r:?}");
    // Tous les mots d'abord…
    assert_eq!(
        m.chercher(json!({ "query": "pomme poire" })).await,
        vec!["deux-mots"]
    );
    // … puis n'importe lequel.
    let r = m.chercher(json!({ "query": "pomme kiwi" })).await;
    assert_eq!(r.len(), 2);
    // Une saisie qui ressemble à la syntaxe FTS5 ne casse rien.
    m.ok("chercher", json!({ "query": "\"( OR * NEAR" })).await;
}

#[tokio::test]
async fn cinquante_revisions_au_plus() {
    let m = Mem::new().await;
    m.ecrire("versions", "journal", "Versions", "v0\n").await;
    for i in 1..=50 {
        let rev = m.revision("versions").await;
        m.ok(
            "ecrire",
            json!({ "slug": "versions", "type": "journal", "description": "Versions",
                    "body": format!("v{i}\n"), "revision": rev }),
        )
        .await;
    }
    let note = index::note(&m.service.principal.pool, "versions")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        index::nombre_de_revisions(&m.service.principal.pool, note.id)
            .await
            .unwrap(),
        50
    );
    // La plus ancienne (v0) est partie, la plus récente est là.
    let (anciennes,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM revisions WHERE contenu LIKE '%v0' || char(10)")
            .fetch_one(&m.service.principal.pool)
            .await
            .unwrap();
    assert_eq!(anciennes, 0);
}

#[tokio::test]
async fn reindexer_redonne_le_meme_index() {
    let m = Mem::new().await;
    m.ecrire(
        "un",
        "user",
        "Profil",
        "# Profil\n\nVoir [[deux]] et [[absente]].\n",
    )
    .await;
    m.ecrire("deux", "project", "Projet", "projet [[un]]\n")
        .await;
    m.ecrire("trois", "decision", "Décision", "décision prise\n")
        .await;
    m.ok("archiver", json!({ "slug": "trois" })).await;

    let notes_avant = m.get_json("/api/notes?archived=1").await.1;
    let graphe_avant = m.get_json("/api/graphe").await.1;
    let recherche_avant = m.chercher(json!({ "query": "projet profil" })).await;

    // Index vidé (notes, liens, recherche).
    for sql in [
        "DELETE FROM notes_fts",
        "DELETE FROM links",
        "DELETE FROM notes",
    ] {
        sqlx::query(sql)
            .execute(&m.service.principal.pool)
            .await
            .unwrap();
    }
    assert_eq!(m.get_json("/api/notes").await.1, json!([]));

    let mut out = Vec::new();
    dashu::memoire::cli::executer(&m.config, &["reindexer"], &mut out)
        .await
        .unwrap();
    assert!(String::from_utf8(out).unwrap().contains("3 notes"));

    // Le jeton reste valable (les requêtes suivantes l'utilisent).
    assert_eq!(m.get_json("/api/notes?archived=1").await.1, notes_avant);
    assert_eq!(m.get_json("/api/graphe").await.1, graphe_avant);
    assert_eq!(
        m.chercher(json!({ "query": "projet profil" })).await,
        recherche_avant
    );
    let note = index::note(&m.service.principal.pool, "trois")
        .await
        .unwrap()
        .unwrap();
    assert!(note.archived_at.is_some());
}

#[tokio::test]
async fn archiver_puis_restaurer() {
    let m = Mem::new().await;
    m.ecrire("vieille", "project", "Ancien projet", "motarchive\n")
        .await;
    m.ecrire("autre", "project", "Autre", "x\n").await;

    assert_eq!(
        m.ok("archiver", json!({ "slug": "vieille" })).await,
        "Archivée : vieille"
    );
    assert!(!m.vault().join("project/vieille.md").exists());
    assert!(m.vault().join("archives/project/vieille.md").exists());

    let contexte = m.ok("contexte", json!({})).await;
    assert!(!contexte.contains("vieille"), "{contexte}");
    assert!(contexte.contains("autre"));
    assert!(
        m.chercher(json!({ "query": "motarchive" }))
            .await
            .is_empty()
    );
    assert_eq!(
        m.chercher(json!({ "query": "motarchive", "archived": true }))
            .await,
        vec!["vieille"]
    );
    let lu = m.ok("lire", json!({ "slugs": ["vieille"] })).await;
    assert!(lu.contains("motarchive") && lu.contains("archivée"), "{lu}");

    assert_eq!(
        m.ok("archiver", json!({ "slug": "vieille", "restaurer": true }))
            .await,
        "Restaurée : vieille"
    );
    assert!(m.vault().join("project/vieille.md").exists());
    assert!(!m.vault().join("archives/project/vieille.md").exists());
    assert_eq!(
        m.chercher(json!({ "query": "motarchive" })).await,
        vec!["vieille"]
    );
}
