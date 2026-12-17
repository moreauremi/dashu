//! Mémoire de Claude, de bout en bout : le VRAI service (`serveur::serve_on`,
//! sur 127.0.0.1:0, avec des dossiers neufs) et l'outil « Mémoire » de dashu
//! qui le lit avec le jeton de lecture.
//!
//! Les jetons sont créés comme sur le serveur (`cli::executer`), les notes
//! écrites par MCP avec le jeton d'écriture, un run et des relevés de quota
//! déposés avec le jeton de journal. Ensuite dashu liste, ouvre une note
//! (liens wiki, rétroliens), sert le graphe, les runs (liste, détail,
//! capture) et le quota (page et bandeau). Aucun faux service ici : c'est
//! ce que verra Rémi.

use std::path::PathBuf;
use std::time::Duration;

use crate::common::*;
use axum::http::StatusCode;
use dashu::memoire::cli;
use dashu::memoire::serveur::{self, ServiceConfig};
use serde_json::{Value, json};

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

pub(crate) struct Reel {
    pub(crate) base: String,
    pub(crate) dir: PathBuf,
    pub(crate) ecriture: String,
    journal: String,
    pub(crate) lecture: String,
    /// Le jeton de portée `service` (étape 5).
    pub(crate) service: String,
    pub(crate) http: reqwest::Client,
}

impl Drop for Reel {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Crée un jeton avec la commande du serveur ; il n'est jamais affiché.
async fn jeton(config: &ServiceConfig, nom: &str, portee: &str) -> String {
    let mut out = Vec::new();
    cli::executer(config, &["jeton", "creer", nom, portee], &mut out)
        .await
        .unwrap();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .find(|l| l.starts_with("mem_"))
        .expect("jeton affiché")
        .to_string()
}

pub(crate) async fn demarrer() -> Reel {
    let n: u64 = rand::random();
    let dir = std::env::temp_dir().join(format!("memoire-bout-en-bout-{n:016x}"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut config = ServiceConfig::new(
        format!("sqlite://{}", dir.join("index.db").display()),
        dir.join("vault"),
        dir.join("runs"),
    );
    // Balayage rapproché : une épingle posée à la main est vite prise.
    config.rescan = Duration::from_millis(200);
    config.rafale = 100_000;
    let ecriture = jeton(&config, "claude", "ecriture").await;
    let journal = jeton(&config, "claude-auto", "journal").await;
    let lecture = jeton(&config, "dashu", "lecture").await;
    let service = jeton(&config, "dashu-service", "service").await;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let serveur_config = config.clone();
    tokio::spawn(async move {
        serveur::serve_on(serveur_config, listener).await.unwrap();
    });
    let http = reqwest::Client::new();
    for _ in 0..100 {
        if http
            .get(format!("{base}/health"))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Reel {
        base,
        dir,
        ecriture,
        journal,
        lecture,
        service,
        http,
    }
}

impl Reel {
    /// Un outil MCP, avec le jeton d'écriture : le texte de la réponse.
    pub(crate) async fn outil(&self, nom: &str, arguments: Value) -> String {
        let reponse: Value = self
            .http
            .post(format!("{}/mcp", self.base))
            .bearer_auth(&self.ecriture)
            .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                           "params": { "name": nom, "arguments": arguments } }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(reponse["result"]["isError"], false, "{nom} : {reponse}");
        reponse["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string()
    }

    /// Dépose un run minimal (métadonnées et une ligne) avec le jeton de journal.
    pub(crate) async fn deposer_run(&self, titre: &str, debut: i64) {
        let lignes = [
            json!({ "memoire_run": { "compte": "perso", "agent_type": "dev", "modele": "sonnet",
                "effort": "high", "titre": titre, "statut": "ok", "debut": debut,
                "fin": debut + 60, "outils": 1, "tokens": 1000 } }),
            json!({ "type": "user", "message": { "role": "user", "content": titre } }),
        ];
        let corps = lignes.iter().map(Value::to_string).collect::<Vec<_>>();
        let reponse = self
            .deposer("/api/runs", &self.journal, corps.join("\n"))
            .await;
        assert_eq!(reponse.status(), 201, "{}", reponse.text().await.unwrap());
    }

    async fn deposer(&self, chemin: &str, jeton: &str, corps: String) -> reqwest::Response {
        self.http
            .post(format!("{}{chemin}", self.base))
            .bearer_auth(jeton)
            .body(corps)
            .send()
            .await
            .unwrap()
    }
}

fn maintenant() -> i64 {
    dashu::time::now()
}

#[tokio::test]
async fn le_service_reel_et_dashu_de_bout_en_bout() {
    let reel = demarrer().await;

    // 1. Des notes, écrites par MCP avec le jeton d'écriture.
    reel.outil(
        "ecrire",
        json!({ "slug": "profil-remi", "type": "user", "description": "Qui est Rémi",
                "tags": ["claude", "profil"],
                "body": "# Profil de Rémi\n\nVoir [[gardien-quota]] et [[note-absente]].\n" }),
    )
    .await;
    reel.outil(
        "ecrire",
        json!({ "slug": "gardien-quota", "type": "decision",
                "description": "Le gardien prévient, Rémi décide", "tags": ["claude"],
                "body": "# Gardien de quota\n\nÀ 95 %, il prévient. Voir [[profil-remi]].\n" }),
    )
    .await;
    // Jamais d'épingle par MCP : Rémi épingle à la main, sur le serveur.
    // Le jeton d'écriture n'y peut rien (voir tests/integration/memoire_serveur.rs) ; ici
    // on joue la commande du serveur, et le balayage la prend.
    let mut config = ServiceConfig::new(
        format!("sqlite://{}", reel.dir.join("index.db").display()),
        reel.dir.join("vault"),
        reel.dir.join("runs"),
    );
    config.rescan = Duration::from_millis(200);
    let mut out = Vec::new();
    cli::executer(&config, &["epingler", "profil-remi"], &mut out)
        .await
        .unwrap();
    assert!(String::from_utf8(out).unwrap().contains("Épinglée"));

    // 2. Un run (JSON lines : métadonnées, puis transcription) et du quota,
    // avec le jeton de journal.
    let debut = maintenant() - 600;
    let lignes = [
        json!({ "memoire_run": { "compte": "perso", "agent_type": "explorateur",
            "modele": "sonnet", "effort": "high", "titre": "Explorer le dépôt",
            "statut": "ok", "debut": debut, "fin": debut + 120, "outils": 4, "tokens": 4321 } }),
        json!({ "type": "user", "message": { "role": "user", "content": "Explore le dépôt" } }),
        json!({ "type": "user", "message": { "role": "user", "content": [
            { "type": "tool_result", "tool_use_id": "t1", "content": [
                { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": PNG } } ] } ] } }),
        json!({ "type": "assistant", "message": { "role": "assistant", "content": [
            { "type": "text", "text": "## Rapport\n\nLe dépôt est **propre**." } ] } }),
    ];
    let corps = lignes
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let reponse = reel.deposer("/api/runs", &reel.journal, corps).await;
    assert_eq!(reponse.status(), 201, "{}", reponse.text().await.unwrap());
    let run: Value = reponse.json().await.unwrap();
    let id = run["id"].as_str().unwrap().to_string();

    let t = maintenant();
    let releves = json!([
        { "compte": "perso", "fenetre": "five_hour", "pourcentage": 96.0, "resets_at": t + 3600 },
        { "compte": "perso", "fenetre": "seven_day", "pourcentage": 62.0, "resets_at": t + 3 * 86_400 },
        { "compte": "ecole", "fenetre": "five_hour", "pourcentage": 10.0, "resets_at": t + 7200 },
        { "compte": "ecole", "fenetre": "seven_day", "pourcentage": 30.0, "resets_at": t + 3 * 86_400 },
    ]);
    let reponse = reel
        .deposer("/api/quota", &reel.journal, releves.to_string())
        .await;
    assert_eq!(reponse.status(), 200, "{}", reponse.text().await.unwrap());
    let verdict: Value = reponse.json().await.unwrap();
    assert_eq!(verdict["alerte"]["niveau"], "preparer");

    // Le balayage a pris l'épingle.
    let mut epinglee = false;
    for _ in 0..100 {
        let notes: Value = reel
            .http
            .get(format!("{}/api/notes", reel.base))
            .bearer_auth(&reel.lecture)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if notes
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["slug"] == "profil-remi" && n["pinned"] == true)
        {
            epinglee = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(epinglee, "l'épingle posée par la commande n'est pas prise");

    // 3. dashu, relié au vrai service avec le jeton de lecture.
    let app = TestApp::with_memoire(&reel.base, &reel.lecture, Duration::from_secs(5)).await;
    dashu::registry::grant(&app.state.db, ALICE, "memoire")
        .await
        .unwrap();
    let mut alice = app.logged_in(ALICE).await;
    for slug in ["perso", "ecole", "entreprise"] {
        let espace = app.space_id(ALICE, slug).await;
        let reponse = alice
            .post(
                &format!("/settings/spaces/{espace}/tools/memoire"),
                &[("shown", "1")],
            )
            .await;
        assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{slug}");
    }

    // La liste : les deux notes, l'épinglée en tête.
    let page = alice.get("/memoire").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let (profil, gardien) = (
        page.body.find("profil-remi").expect("profil-remi listée"),
        page.body
            .find("gardien-quota")
            .expect("gardien-quota listée"),
    );
    assert!(page.body.contains("Épinglées"), "{}", page.body);
    assert!(profil < gardien);
    assert!(page.body.contains("Qui est Rémi"));
    // La recherche passe par le service.
    let recherche = alice.get("/memoire?q=gardien").await;
    assert!(recherche.body.contains("gardien-quota"));
    assert!(!recherche.body.contains("Qui est Rémi"));

    // Une note : liens wiki (un manquant, non cliquable) et rétroliens.
    let note = alice.get("/memoire/n/profil-remi").await;
    assert_eq!(note.status, StatusCode::OK, "{}", note.body);
    assert!(note.body.contains(r#"href="/memoire/n/gardien-quota""#));
    assert!(note.body.contains(r#"<span class="wiki-manquant""#));
    assert!(!note.body.contains("/memoire/n/note-absente"));
    assert!(note.body.contains("Rétroliens · 1"), "{}", note.body);
    assert!(note.body.contains("Liens sortants · 2"), "{}", note.body);
    let autre = alice.get("/memoire/n/gardien-quota").await;
    assert!(autre.body.contains("À 95 %, il prévient."));
    assert_eq!(
        alice.get("/memoire/n/inconnue").await.status,
        StatusCode::NOT_FOUND
    );

    // Le graphe JSON : deux nœuds, les arêtes dans les deux sens, le lien manquant.
    let graphe = alice.get("/memoire/graphe.json").await;
    assert_eq!(graphe.status, StatusCode::OK);
    let graphe: Value = serde_json::from_str(&graphe.body).unwrap();
    assert_eq!(graphe["noeuds"].as_array().unwrap().len(), 2, "{graphe}");
    let aretes = graphe["aretes"].as_array().unwrap();
    for arete in [
        json!(["profil-remi", "gardien-quota"]),
        json!(["gardien-quota", "profil-remi"]),
        json!(["profil-remi", "note-absente"]),
    ] {
        assert!(aretes.contains(&arete), "{arete} absente : {aretes:?}");
    }
    // L'épinglée est dite épinglée dans le graphe, l'autre non.
    let noeuds = graphe["noeuds"].as_array().unwrap();
    let epinglee =
        |slug: &str| noeuds.iter().find(|n| n["slug"] == slug).unwrap()["epinglee"].clone();
    assert_eq!(epinglee("profil-remi"), true);
    assert_eq!(epinglee("gardien-quota"), false);
    // La page : trois arêtes (un lien dans les deux sens, un lien vers une
    // note à écrire) font deux liens distincts, pas trois.
    let page = alice.get("/memoire/graphe").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("2 notes · 2 liens"), "{}", page.body);

    // Les runs : liste, détail (rapport rendu, capture), image relayée.
    let runs = alice.get("/memoire/runs").await;
    assert_eq!(runs.status, StatusCode::OK, "{}", runs.body);
    assert!(runs.body.contains("Explorer le dépôt"));
    let detail = alice.get(&format!("/memoire/runs/{id}")).await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.body);
    assert!(
        detail.body.contains("<strong>propre</strong>"),
        "{}",
        detail.body
    );
    assert!(
        detail
            .body
            .contains(&format!("/memoire/runs/{id}/fichiers/001.png"))
    );
    let image = alice
        .get(&format!("/memoire/runs/{id}/fichiers/001.png"))
        .await;
    assert_eq!(image.status, StatusCode::OK);
    assert_eq!(image.header("content-type"), "image/png");
    assert!(image.bytes.starts_with(b"\x89PNG"));
    // Le rapport et la transcription ne sont pas relayés comme images.
    for nom in ["run.md", "transcript.jsonl"] {
        assert_eq!(
            alice
                .get(&format!("/memoire/runs/{id}/fichiers/{nom}"))
                .await
                .status,
            StatusCode::NOT_FOUND,
            "{nom}"
        );
    }

    // Le quota par compte (ici en alerte : le service parle par le bandeau),
    // et le bandeau sur chaque page.
    let quota = alice.get("/memoire/quota").await;
    assert_eq!(quota.status, StatusCode::OK, "{}", quota.body);
    for attendu in ["perso", "ecole", "96"] {
        assert!(
            quota.body.contains(attendu),
            "{attendu} absent : {}",
            quota.body
        );
    }
    assert!(quota.body.contains("data-mem-banner"), "{}", quota.body);
    assert!(alice.get("/memoire").await.body.contains("data-mem-banner"));

    // Le zip du vault : relayé, avec les deux notes.
    let zip = alice.get("/memoire/vault.zip").await;
    assert_eq!(zip.status, StatusCode::OK);
    assert_eq!(&zip.bytes[..2], b"PK");
    let texte = String::from_utf8_lossy(&zip.bytes);
    assert!(texte.contains("user/profil-remi.md") && texte.contains("decision/gardien-quota.md"));

    // Le jeton de lecture ne peut rien écrire : dashu n'a que des lectures.
    let refus = reel
        .http
        .post(format!("{}/api/quota", reel.base))
        .bearer_auth(&reel.lecture)
        .json(&releves[0])
        .send()
        .await
        .unwrap();
    assert_eq!(refus.status(), 403);
}
