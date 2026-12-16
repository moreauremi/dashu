//! L'outil « Mémoire » de dashu (SPEC, « Mémoire de Claude », étape 5) : les
//! pages qui montrent, en lecture seule, ce que le service de la mémoire garde.
//!
//! Le service est remplacé par un faux service local, qui répond comme le
//! contrat de `src/memoire/modele.rs` (les DTO de l'API REST) et retient
//! chaque requête. Aucun appel réel.
//!
//! Suppositions sur le service (à tenir côté service) :
//!   * l'identifiant d'un run, `AAAA-MM-JJ/HHMMSS-agent`, est envoyé en deux
//!     morceaux de chemin : `/api/runs/2026-12-08/101500-x` et
//!     `/api/runs/2026-12-08/101500-x/fichiers/001.png` ;
//!   * `GET /api/notes` accepte `q`, `type` et `tag` ; `GET /api/runs` accepte
//!     `compte` et `statut`.

use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use crate::common::*;
use axum::Json;
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

/// Le jeton `dashu` des tests : il ne doit sortir de dashu que vers le service.
const TOKEN: &str = "mem_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
/// Délai d'un appel dans les tests (5 secondes en vrai).
const TIMEOUT: Duration = Duration::from_millis(1500);

const RUN_A: &str = "2026-12-08/101500-explorateur";
const RUN_A_HREF: &str = "2026-12-08/101500-explorateur";
const RUN_B: &str = "2026-12-08/093000-testeur";

/// Les pages de l'outil, avec un exemple de chaque adresse.
const PAGES: &[&str] = &[
    "/memoire",
    "/memoire/n/profil-remi",
    "/memoire/graphe",
    "/memoire/graphe.json",
    "/memoire/historique",
    "/memoire/runs",
    "/memoire/runs/2026-12-08/101500-explorateur",
    "/memoire/runs/2026-12-08/101500-explorateur/fichiers/001.png",
    "/memoire/quota",
    "/memoire/vault.zip",
];

// ---------------------------------------------------------------------
// Le faux service
// ---------------------------------------------------------------------

/// Une requête reçue par le faux service.
#[derive(Clone, Debug)]
struct Seen {
    method: String,
    /// Chemin et paramètres, tels que reçus (`%2F` non décodé).
    target: String,
    authorization: String,
    has_origin: bool,
}

struct FakeState {
    seen: Vec<Seen>,
    /// Le quota que renvoie `/api/quota`.
    quota: Value,
    /// Délai avant chaque réponse.
    slow: Option<Duration>,
    /// Le prochain appel dont le chemin commence ainsi reçoit ce statut.
    refuse: Option<(String, u16)>,
    /// `/api/vault.zip` : `continu` (sans taille annoncée, 3 Mio), `coupe`
    /// (le service coupe la connexion en route) ; sinon le zip habituel.
    zip: Option<&'static str>,
    /// Lignes de `/api/historique` et runs de `/api/runs` (sans filtre de
    /// compte) imposés par un test ; sinon `historique_lignes` et `runs()`.
    stats: Option<(Vec<Value>, Vec<Value>)>,
    /// Points de `/api/quota/historique` ; sans eux, 404 (service ancien).
    quota_points: Option<Vec<Value>>,
}

#[derive(Clone)]
struct Fake {
    base: String,
    state: Arc<Mutex<FakeState>>,
}

impl Fake {
    fn seen(&self) -> Vec<Seen> {
        self.state.lock().unwrap().seen.clone()
    }

    /// Les chemins reçus (sans les paramètres), pour un jeu de GET.
    /// Les adresses appelées, sans l'historique du quota (relu à chaque page,
    /// sans cache : ces tests comptent les appels des statistiques).
    fn targets(&self) -> Vec<String> {
        self.seen()
            .into_iter()
            .map(|s| s.target)
            .filter(|t| !t.starts_with("/api/quota/historique"))
            .collect()
    }

    fn set_quota(&self, quota: Value) {
        self.state.lock().unwrap().quota = quota;
    }

    fn slow(&self, delay: Duration) {
        self.state.lock().unwrap().slow = Some(delay);
    }

    fn zip(&self, mode: &'static str) {
        self.state.lock().unwrap().zip = Some(mode);
    }

    fn set_stats(&self, lignes: Vec<Value>, runs: Vec<Value>) {
        self.state.lock().unwrap().stats = Some((lignes, runs));
    }

    fn set_quota_points(&self, points: Vec<Value>) {
        self.state.lock().unwrap().quota_points = Some(points);
    }

    fn refuse(&self, prefix: &str, status: u16) {
        self.state.lock().unwrap().refuse = Some((prefix.into(), status));
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// Une fenêtre de quota qui se remet à zéro dans `resets_in` secondes.
fn window(percent: f64, resets_in: i64, pace: f64) -> Value {
    let now = unix_now();
    json!({
        "pourcentage": percent,
        "resets_at": now + resets_in,
        "releve_at": now - 20,
        "rythme": pace,
    })
}

const HALF_WEEK: i64 = 3 * 86_400 + 12 * 3600;

/// Deux comptes à mi-semaine (rythme de 50 %) : « perso » à 62 % (en avance de
/// 12 points), « école » à 30 %.
fn quota_calm() -> Value {
    json!({
        "comptes": [
            { "compte": "perso", "five_hour": window(40.0, 3600, 20.0), "seven_day": window(62.0, HALF_WEEK, 50.0) },
            { "compte": "école", "five_hour": window(10.0, 7200, 40.0), "seven_day": window(30.0, HALF_WEEK, 50.0) }
        ],
        "alerte": null
    })
}

fn quota_alert(level: &str, five: f64, message: &str) -> Value {
    json!({
        "comptes": [
            { "compte": "perso", "five_hour": window(five, 3600, 20.0), "seven_day": window(62.0, HALF_WEEK, 50.0) },
            { "compte": "école", "five_hour": window(10.0, 7200, 40.0), "seven_day": window(30.0, HALF_WEEK, 50.0) }
        ],
        "alerte": {
            "niveau": level,
            "compte": "perso",
            "fenetre": "five_hour",
            "vers": "école",
            "message": message
        }
    })
}

fn notes() -> Vec<Value> {
    vec![
        json!({
            "slug": "profil-remi", "title": "Profil Rémi", "type": "user",
            "description": "Qui est Rémi et comment lui répondre", "tags": ["claude", "profil"],
            "pinned": true, "updated": "2026-12-08"
        }),
        json!({
            "slug": "gardien-quota", "title": "Gardien de quota", "type": "decision",
            "description": "Le gardien prévient, Rémi bascule", "tags": ["claude", "quota"],
            "pinned": false, "updated": "2026-12-07"
        }),
        json!({
            "slug": "grille-routage", "title": "Grille de routage", "type": "reference",
            "description": "Quel modèle pour quelle tâche", "tags": ["claude"],
            "pinned": false, "updated": "2026-12-06"
        }),
    ]
}

fn note_json(slug: &str) -> Option<Value> {
    let resume = notes().into_iter().find(|n| n["slug"] == slug)?;
    let mut note = resume;
    match slug {
        "profil-remi" => {
            note["body_md"] = json!(
                "# Profil Rémi\n\nVoir [[gardien-quota]], [[grille-routage|la grille]] et [[note-absente]].\n\n\
                 Vers soi-même : [[profil-remi]].\n\n\
                 <script>alert('xss')</script>\n\n<img src=x onerror=alert(1)>\n\n`[[dans-du-code]]`\n\n\
                 ![pixel](https://tracker.example/p.png)\n\n<img src=\"https://tracker.example/q.png\" alt=\"q\">\n"
            );
            note["revision"] = json!("a1b2c3d4e5f6");
            note["liens"] = json!([
                { "slug": "gardien-quota", "title": "Gardien de quota", "existe": true },
                { "slug": "grille-routage", "title": "Grille de routage", "existe": true },
                { "slug": "note-absente", "title": null, "existe": false }
            ]);
            note["retroliens"] =
                json!([{ "slug": "grille-routage", "title": "Grille de routage" }]);
        }
        "gardien-quota" => {
            // Un en-tête resté devant le corps ne s'affiche pas comme du texte.
            note["body_md"] = json!(
                "---\ntype: decision\ndescription: Le gardien prévient\ntags: [claude]\n---\n# Gardien\n\nÀ 95 %, il prévient.\n"
            );
            note["revision"] = json!("0f0f0f0f0f0f");
            note["liens"] = json!([]);
            note["retroliens"] = json!([{ "slug": "profil-remi", "title": "Profil Rémi" }]);
        }
        _ => {
            note["body_md"] = json!("# Grille\n\nOpus pour les plans.\n");
            note["revision"] = json!("111111111111");
            note["liens"] =
                json!([{ "slug": "profil-remi", "title": "Profil Rémi", "existe": true }]);
            note["retroliens"] = json!([]);
        }
    }
    Some(note)
}

fn runs() -> Vec<Value> {
    vec![
        json!({
            "id": RUN_A, "compte": "perso", "agent_type": "explorateur", "modele": "sonnet",
            "effort": "high", "titre": "Explorer le dépôt", "statut": "ok",
            "debut": 1_796_725_000_i64, "fin": 1_796_725_720_i64, "outils": 14, "tokens": 12345
        }),
        json!({
            "id": RUN_B, "compte": "école", "agent_type": "testeur", "modele": "opus",
            "effort": "medium", "titre": "Lancer les tests", "statut": "echec",
            "debut": 1_796_720_000_i64, "fin": null, "outils": 3, "tokens": 999
        }),
    ]
}

/// Les combinaisons de l'usage : (modèle, compte, agent, effort, poids). Un
/// agent porte du HTML : il doit être échappé partout.
const COMBOS: [(&str, &str, &str, &str, i64); 4] = [
    ("haiku", "perso", "explorateur", "low", 1),
    ("sonnet", "perso", "testeur", "medium", 3),
    ("opus", "école", "architecte", "high", 2),
    (
        "sonnet (fast)",
        "école",
        "<script>alert('hist')</script>",
        "medium",
        1,
    ),
];

/// Minuit à Paris, `d` jours avant aujourd'hui : le `jour` que rend le service
/// (heure d'été comprise, donc pas toujours 86 400 secondes d'écart).
fn jour_paris(d: i64) -> i64 {
    dashu::time::day_start(dashu::time::paris_date(unix_now()) - chrono::Duration::days(d))
}

/// Ce que renvoie `/api/historique` : 90 jours de Paris finissant aujourd'hui,
/// une ligne par jour et par combinaison.
fn historique_lignes() -> Vec<Value> {
    let mut lignes = Vec::new();
    for d in 0..90_i64 {
        for (modele, compte, agent, effort, k) in COMBOS {
            lignes.push(json!({
                "jour": jour_paris(d), "modele": modele, "palier": "standard",
                "compte": compte, "agent": agent, "effort": effort, "statut": "ok",
                "runs": 1, "duree": 600, "outils": 5, "messages": 10 * k,
                "entree": 1_000 * k + d, "sortie": 500 * k, "reflexion": 50 * k,
                "cache_5m": 20_000 * k, "cache_1h": 5_000 * k, "cache_lu": 300_000 * k,
                "recherches_web": 0
            }));
        }
    }
    lignes
}

/// 130 runs de 10 minutes, un toutes les 3 heures (16 jours) ; un sur dix en
/// échec ; trois pages de 50, 50 et 30.
fn runs_statistiques(now: i64) -> Vec<Value> {
    (0..130_i64)
        .map(|i| {
            let debut = now - 600 - i * 3 * 3600;
            json!({
                "id": format!("2026-12-01/{i:06}-stat"), "compte": if i % 2 == 0 { "perso" } else { "école" },
                "agent_type": "testeur", "modele": "sonnet", "effort": "medium",
                "titre": format!("Run {i}"), "statut": if i % 10 == 0 { "echec" } else { "ok" },
                "debut": debut, "fin": debut + 600, "outils": 1, "tokens": 1
            })
        })
        .collect()
}

/// Le contenu d'une capture : la signature d'un PNG, puis du bruit.
fn png() -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(b"fausse-capture-d-ecran");
    bytes
}

/// Un corps rendu en continu (sans taille annoncée) : `restant` octets, puis,
/// si `coupe`, une erreur (hyper coupe alors la connexion).
struct Flux {
    restant: usize,
    coupe: bool,
}

impl tokio::io::AsyncRead for Flux {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if self.restant == 0 {
            return Poll::Ready(if self.coupe {
                Err(std::io::Error::other("coupé"))
            } else {
                Ok(())
            });
        }
        let n = self.restant.min(buf.remaining()).min(64 * 1024);
        buf.put_slice(&vec![b'z'; n]);
        self.restant -= n;
        Poll::Ready(Ok(()))
    }
}

fn en_continu(content_type: &'static str, restant: usize, coupe: bool) -> Response {
    let mut response =
        axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(Flux { restant, coupe }))
            .into_response();
    response
        .headers_mut()
        .insert("content-type", content_type.parse().unwrap());
    response
}

/// Un zip du vault : un fichier `.md` par note.
async fn vault_zip() -> Vec<u8> {
    let mut zip = dashu::export::zip::ZipWriter::new(Vec::new());
    for (name, body) in [
        ("user/profil-remi.md", "# Profil Rémi\n"),
        ("decision/gardien-quota.md", "# Gardien\n"),
        ("reference/grille-routage.md", "# Grille\n"),
    ] {
        zip.add_bytes(name, (0, 0x21), body.as_bytes())
            .await
            .unwrap();
    }
    zip.finish().await.unwrap()
}

fn query_of(target: &str) -> Vec<(String, String)> {
    target
        .split_once('?')
        .map(|(_, q)| {
            form_urlencoded::parse(q.as_bytes())
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect()
        })
        .unwrap_or_default()
}

fn param<'a>(query: &'a [(String, String)], key: &str) -> Option<&'a str> {
    query
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// Le faux service : le contrat, sans aucune logique de la mémoire.
async fn service(State(state): State<Arc<Mutex<FakeState>>>, request: Request) -> Response {
    let method = request.method().to_string();
    let target = request
        .uri()
        .path_and_query()
        .map(|p| p.to_string())
        .unwrap_or_default();
    let authorization = request
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let has_origin = request.headers().contains_key("origin");
    let (slow, quota, refused, zip, stats, quota_points) = {
        let mut s = state.lock().unwrap();
        s.seen.push(Seen {
            method: method.clone(),
            target: target.clone(),
            authorization: authorization.clone(),
            has_origin,
        });
        let refused = match s.refuse.clone() {
            Some((prefix, status)) if target.starts_with(&prefix) => {
                s.refuse = None;
                Some(status)
            }
            _ => None,
        };
        (
            s.slow,
            s.quota.clone(),
            refused,
            s.zip,
            s.stats.clone(),
            s.quota_points.clone(),
        )
    };
    if let Some(delay) = slow {
        tokio::time::sleep(delay).await;
    }
    if authorization != format!("Bearer {TOKEN}") {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "erreur": "Jeton manquant ou invalide." })),
        )
            .into_response();
    }
    if let Some(status) = refused {
        return (
            StatusCode::from_u16(status).unwrap(),
            Json(json!({ "erreur": "Refusé pour le test." })),
        )
            .into_response();
    }
    if method != "GET" {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }

    let path = target.split('?').next().unwrap_or("").to_string();
    let query = query_of(&target);
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let not_found = || {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "erreur": "Introuvable." })),
        )
            .into_response()
    };
    match segments.as_slice() {
        ["api", "notes"] => {
            let q = param(&query, "q").unwrap_or("").to_lowercase();
            let kind = param(&query, "type");
            let tag = param(&query, "tag");
            let list: Vec<Value> = notes()
                .into_iter()
                .filter(|n| kind.is_none_or(|k| n["type"] == k))
                .filter(|n| tag.is_none_or(|t| n["tags"].as_array().unwrap().iter().any(|x| x == t)))
                .filter(|n| {
                    q.is_empty()
                        || n["title"].as_str().unwrap().to_lowercase().contains(&q)
                        || n["description"].as_str().unwrap().to_lowercase().contains(&q)
                        || n["slug"].as_str().unwrap().contains(&q)
                })
                .map(|mut n| {
                    if !q.is_empty() {
                        n["snippet"] =
                            json!(format!("… le \u{1}{q}\u{2} <b>prévient</b> …"));
                    }
                    n
                })
                .collect();
            Json(list).into_response()
        }
        ["api", "notes", slug] => match note_json(slug) {
            Some(note) => Json(note).into_response(),
            None => not_found(),
        },
        ["api", "graphe"] => Json(json!({
            "noeuds": [
                { "slug": "profil-remi", "title": "Profil Rémi", "type": "user", "degre": 3, "epinglee": true },
                { "slug": "gardien-quota", "title": "Gardien de quota", "type": "decision", "degre": 2, "epinglee": false },
                { "slug": "grille-routage", "title": "Grille de routage", "type": "reference", "degre": 1 }
            ],
            // Cinq arêtes pour trois liens : un lien dans les deux sens, un
            // lien répété et un lien d'une note vers elle-même ne comptent pas
            // deux fois (voir `Graphe::nb_liens`).
            "aretes": [
                ["profil-remi", "gardien-quota"],
                ["gardien-quota", "profil-remi"],
                ["profil-remi", "note-absente"],
                ["gardien-quota", "grille-routage"],
                ["gardien-quota", "grille-routage"],
                ["grille-routage", "grille-routage"]
            ]
        }))
        .into_response(),
        ["api", "runs"] => {
            let compte = param(&query, "compte");
            let statut = param(&query, "statut");
            let avant = param(&query, "avant").and_then(|a| a.parse::<i64>().ok());
            // Le compte « masse » a de quoi remplir une page (50), puis un reste.
            let all = if compte == Some("masse") {
                (0..51)
                    .map(|i| {
                        json!({
                            "id": format!("2026-12-01/{i:06}-masse"), "compte": "masse",
                            "agent_type": "masse", "titre": format!("Run {i}"), "statut": "ok",
                            "debut": 1_790_000_000_i64 - i, "outils": 1, "tokens": 1
                        })
                    })
                    .collect()
            } else if let (Some((_, imposes)), None) = (&stats, compte) {
                let mut imposes = imposes.clone();
                imposes.sort_by_key(|r| std::cmp::Reverse(r["debut"].as_i64().unwrap()));
                imposes
            } else {
                runs()
            };
            let mut list: Vec<Value> = all
                .into_iter()
                .filter(|r| avant.is_none_or(|a| r["debut"].as_i64().unwrap() < a))
                .filter(|r| compte.is_none_or(|c| r["compte"] == c))
                .filter(|r| statut.is_none_or(|s| r["statut"] == s))
                .collect();
            list.truncate(50);
            Json(list).into_response()
        }
        ["api", "runs", day, run_name] => {
            // L'identifiant arrive en deux morceaux : le jour, puis le nom.
            let id = format!("{day}/{run_name}");
            // Les runs imposés par un test (`set_stats`) ont aussi leur détail.
            let imposes = stats.map(|(_, r)| r).unwrap_or_default();
            let Some(run) = runs()
                .into_iter()
                .chain(imposes)
                .find(|r| r["id"] == id.as_str())
            else {
                return not_found();
            };
            let mut run = run;
            run["rapport_md"] = json!(
                "# Rapport\n\nTout est **ok**.\n\n<script>alert('rapport')</script>\n\n[[pas-un-lien-wiki]]\n\n\
                 ![pixel](https://tracker.example/r.png)\n\n<img src=\"//tracker.example/s.png\" alt=\"s\">\n"
            );
            run["fichiers"] = json!(["001.png", "run.md", "transcript.jsonl.gz"]);
            Json(run).into_response()
        }
        ["api", "runs", _day, _run, "fichiers", name] => match *name {
            "001.png" => ([("content-type", "image/png")], png()).into_response(),
            // Du HTML qui se dit image : dashu ne le relaie pas.
            "piege.png" => (
                [("content-type", "image/png")],
                "<html><script>alert(1)</script></html>",
            )
                .into_response(),
            // Un type qu'on ne relaie pas.
            "page.html" => (
                [("content-type", "text/html")],
                "<html><script>alert(1)</script></html>",
            )
                .into_response(),
            "transcript.jsonl.gz" => {
                ([("content-type", "application/gzip")], vec![0x1f, 0x8b]).into_response()
            }
            // Plus que le plafond (20 Mio), sans taille annoncée.
            "gros.png" => en_continu("image/png", 21 * 1024 * 1024, false),
            _ => not_found(),
        },
        ["api", "historique"] => {
            let (Some(depuis), Some(jusqua)) = (
                param(&query, "depuis").and_then(|v| v.parse::<i64>().ok()),
                param(&query, "jusqua").and_then(|v| v.parse::<i64>().ok()),
            ) else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "erreur": "depuis et jusqua attendus." })),
                )
                    .into_response();
            };
            let compte = param(&query, "compte");
            let lignes = match stats {
                Some((lignes, _)) => lignes,
                None => historique_lignes(),
            };
            let lignes: Vec<Value> = lignes
                .into_iter()
                .filter(|l| (depuis..jusqua).contains(&l["jour"].as_i64().unwrap()))
                .filter(|l| compte.is_none_or(|c| l["compte"] == c))
                .collect();
            Json(json!({ "depuis": depuis, "jusqua": jusqua, "lignes": lignes, "tronque": false }))
                .into_response()
        }
        ["api", "quota"] => Json(quota).into_response(),
        ["api", "quota", "historique"] => match quota_points {
            Some(points) => Json(json!({ "points": points, "tronque": false })).into_response(),
            None => not_found(),
        },
        ["api", "vault.zip"] => match zip {
            Some("continu") => en_continu("application/zip", 3 * 1024 * 1024, false),
            Some("coupe") => en_continu("application/zip", 200_000, true),
            _ => ([("content-type", "application/zip")], vault_zip().await).into_response(),
        },
        _ => not_found(),
    }
}

/// Démarre le faux service sur un port libre.
async fn fake_service() -> Fake {
    let state = Arc::new(Mutex::new(FakeState {
        seen: Vec::new(),
        quota: quota_calm(),
        slow: None,
        refuse: None,
        zip: None,
        stats: None,
        quota_points: None,
    }));
    let router = axum::Router::new()
        .fallback(service)
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    Fake {
        base: format!("http://{addr}"),
        state,
    }
}

/// Une adresse où rien n'écoute : le service arrêté.
async fn stopped_service() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}")
}

// ---------------------------------------------------------------------
// Aides
// ---------------------------------------------------------------------

/// Identifiants des outils de la barre latérale.
fn sidebar(body: &str) -> Vec<String> {
    let nav = between(body, r#"<div id="nav-tools""#, "</ul>").expect("outils de la barre");
    nav.split(r#"data-tool=""#)
        .skip(1)
        .filter_map(|item| item.split('"').next())
        .map(str::to_string)
        .collect()
}

fn go_words(tree: &Value) -> Vec<String> {
    command_node(tree, &["go"])["children"]
        .as_array()
        .expect("/go")
        .iter()
        .filter_map(|n| n["name"].as_str().map(str::to_string))
        .collect()
}

/// Application reliée au service, Alice autorisée et l'outil affiché dans
/// tous ses espaces.
async fn app_with(base: &str) -> TestApp {
    crate::common::captured_logs();
    let app = TestApp::with_memoire(base, TOKEN, TIMEOUT).await;
    dashu::registry::grant(&app.state.db, ALICE, "memoire")
        .await
        .unwrap();
    let mut alice = app.logged_in(ALICE).await;
    for slug in ["perso", "ecole", "taff"] {
        let id = app.space_id(ALICE, slug).await;
        let response = alice
            .post(
                &format!("/settings/spaces/{id}/tools/memoire"),
                &[("shown", "1")],
            )
            .await;
        assert_eq!(response.status, StatusCode::SEE_OTHER, "{slug}");
    }
    app
}

/// Vérifie qu'une réponse de dashu (corps et en-têtes) ne contient pas le jeton.
fn clean(what: &str, response: &TestResponse) {
    assert!(
        !response.body.contains(TOKEN),
        "jeton dans le corps : {what}"
    );
    assert!(
        !String::from_utf8_lossy(&response.bytes).contains(TOKEN),
        "jeton dans les octets : {what}"
    );
    for (name, value) in &response.headers {
        assert!(
            !value.to_str().unwrap_or_default().contains(TOKEN),
            "jeton dans l'en-tête {name} : {what}"
        );
    }
}

// ---------------------------------------------------------------------
// L'outil n'existe que pour un compte autorisé, avec le service réglé
// ---------------------------------------------------------------------

#[tokio::test]
async fn sans_reglage_l_outil_n_existe_pas() {
    // Ni MEMOIRE_URL ni MEMOIRE_TOKEN : même autorisée, Alice reçoit 404.
    let app = TestApp::new().await;
    assert!(app.state.config.memoire.is_none() && app.state.memoire.is_none());
    dashu::registry::grant(&app.state.db, ALICE, "memoire")
        .await
        .unwrap();
    let mut alice = app.logged_in(ALICE).await;
    let taff = app.space_id(ALICE, "taff").await;
    alice
        .post(
            &format!("/settings/spaces/{taff}/tools/memoire"),
            &[("shown", "1")],
        )
        .await;
    let inconnue = alice.get("/nulle-part").await;
    assert_eq!(inconnue.status, StatusCode::NOT_FOUND);
    for page in PAGES {
        let response = alice.get(page).await;
        assert_eq!(response.status, StatusCode::NOT_FOUND, "{page}");
        assert_eq!(response.body, inconnue.body, "{page}");
    }
    // Autorisée et « affichée », mais sans MEMOIRE_URL ni MEMOIRE_TOKEN :
    // ni barre latérale, ni /go, ni réglages des espaces.
    let accueil = alice.get("/").await;
    assert_eq!(accueil.status, StatusCode::OK);
    assert!(!sidebar(&accueil.body).contains(&"memoire".to_string()));
    assert!(
        !accueil.body.contains(r#"data-tool="memoire""#)
            && !accueil.body.contains(r#"href="/memoire""#)
    );
    assert!(!go_words(&alice.catalogue("/").await).contains(&"memoire".to_string()));
    let reglages = alice.get("/settings/espaces").await;
    assert!(!reglages.body.contains("/tools/memoire"));
    // Pas de carte dans Réglages › Instance : l'outil se règle par l'environnement.
    let instance = alice.get("/settings/instance").await;
    assert!(!instance.body.contains("MEMOIRE_URL") && !instance.body.contains("MEMOIRE_TOKEN"));
}

#[tokio::test]
async fn un_compte_non_autorise_recoit_404_partout() {
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    let mut bob = app.logged_in(BOB).await;
    let mut anonyme = app.client();
    let inconnue = bob.get("/nulle-part").await;
    assert_eq!(inconnue.status, StatusCode::NOT_FOUND);

    for page in PAGES {
        let response = bob.get(page).await;
        assert_eq!(response.status, StatusCode::NOT_FOUND, "{page}");
        // La même page qu'une adresse qui n'existe pas : rien ne dit que
        // l'outil existe.
        assert_eq!(response.body, inconnue.body, "{page}");
        // Sans session non plus : ni page de connexion, ni redirection.
        assert_eq!(
            anonyme.get(page).await.status,
            StatusCode::NOT_FOUND,
            "{page} sans session"
        );
    }
    // Ni dans la barre latérale, ni dans la barre de commandes, ni dans les
    // réglages des espaces.
    let page = bob.get("/").await;
    assert!(!sidebar(&page.body).contains(&"memoire".to_string()));
    assert!(!go_words(&bob.catalogue("/").await).contains(&"memoire".to_string()));
    let settings = bob.get("/settings/espaces").await;
    assert!(!settings.body.contains("/tools/memoire"));
    // Ni par le formulaire des réglages : comme un outil inconnu.
    let taff = app.space_id(BOB, "taff").await;
    let response = bob
        .post(
            &format!("/settings/spaces/{taff}/tools/memoire"),
            &[("shown", "1")],
        )
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    // Et le service n'a pas été appelé pour lui.
    assert!(fake.seen().is_empty(), "{:?}", fake.targets());
}

#[tokio::test]
async fn grant_ouvre_l_outil_et_revoke_le_referme() {
    let fake = fake_service().await;
    crate::common::captured_logs();
    let app = TestApp::with_memoire(&fake.base, TOKEN, TIMEOUT).await;
    let mut alice = app.logged_in(ALICE).await;
    assert_eq!(alice.get("/memoire").await.status, StatusCode::NOT_FOUND);

    let (ok, out, err) = app.run_binary(&["tools", "grant", ALICE, "memoire"]);
    assert!(ok, "{err}");
    assert!(out.contains("a maintenant accès à memoire"), "{out}");
    let (_, out, _) = app.run_binary(&["tools", "list"]);
    assert!(
        out.contains(&format!("memoire (Mémoire) : {ALICE}")),
        "{out}"
    );

    // Autorisée, mais masquée par défaut : retour à l'accueil, comme 1Life.
    let taff = app.space_id(ALICE, "taff").await;
    let settings = alice.get("/settings/espaces").await;
    assert!(
        settings
            .body
            .contains(&format!("/settings/spaces/{taff}/tools/memoire"))
    );
    let back = alice.get("/e/taff/memoire").await;
    assert_eq!(back.status, StatusCode::SEE_OTHER);
    assert!(!sidebar(&alice.get("/e/taff/").await.body).contains(&"memoire".to_string()));

    // Affichée : dans la barre latérale (adresse sans l'espace) et dans /go.
    let shown = alice
        .post(
            &format!("/settings/spaces/{taff}/tools/memoire"),
            &[("shown", "1")],
        )
        .await;
    assert_eq!(shown.status, StatusCode::SEE_OTHER);
    let page = alice.get("/e/taff/").await;
    assert_eq!(
        sidebar(&page.body).last().map(String::as_str),
        Some("memoire")
    );
    assert!(page.body.contains(r#"href="/memoire""#));
    alice.with_header("x-espace", "taff");
    assert!(go_words(&alice.catalogue("/").await).contains(&"memoire".to_string()));
    let tools = alice.get("/e/taff/memoire").await;
    assert_eq!(tools.status, StatusCode::OK, "{}", tools.body);
    assert!(
        tools
            .body
            .contains(r#"aria-current="page" data-tool="memoire""#)
    );

    let (ok, out, _) = app.run_binary(&["tools", "revoke", ALICE, "memoire"]);
    assert!(ok && out.contains("n'a plus accès"), "{out}");
    for page in PAGES {
        assert_eq!(
            alice.get(page).await.status,
            StatusCode::NOT_FOUND,
            "{page}"
        );
    }
}

// ---------------------------------------------------------------------
// Notes : liste, recherche, filtres, note
// ---------------------------------------------------------------------

#[tokio::test]
async fn la_liste_les_epinglees_en_tete_et_la_recherche() {
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get("/memoire").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let body = &page.body;
    for expected in [
        "Profil Rémi",
        "Gardien de quota",
        "Grille de routage",
        "Qui est Rémi et comment lui répondre",
        r#"href="/memoire/n/profil-remi""#,
        "#claude",
        "#quota",
        "Épinglées",
        // Les onglets, le téléchargement du vault.
        r#"href="/memoire/graphe""#,
        r#"href="/memoire/historique""#,
        r#"href="/memoire/quota""#,
        "Télécharger le vault",
        r#"href="/memoire/vault.zip""#,
        // Un filtre par type.
        r#"href="/memoire?type=decision""#,
        // Pas de formulaire d'écriture : lecture seule.
    ] {
        assert!(body.contains(expected), "{expected} absent : {body}");
    }
    let main = between(body, "<main", "</main>").expect("contenu");
    assert!(
        !main.contains("method=\"post\"") && !main.contains("hx-post"),
        "{main}"
    );
    // L'épinglée passe avant les autres.
    let pinned = body.find("Épinglées").unwrap();
    assert!(pinned < body.find("Gardien de quota").unwrap());
    assert!(body.find("Profil Rémi").unwrap() < body.find("Gardien de quota").unwrap());
    assert!(
        page.body
            .contains(r#"aria-current="page" data-tool="memoire""#)
    );

    // Recherche : le texte part au service, l'extrait s'affiche, les mots
    // trouvés marqués, le reste échappé.
    let found = alice.get("/memoire?q=quota").await;
    assert_eq!(found.status, StatusCode::OK);
    assert!(found.body.contains("Gardien de quota"));
    assert!(!found.body.contains("Grille de routage"));
    assert!(found.body.contains("<mark>quota</mark>"), "{}", found.body);
    assert!(found.body.contains("&lt;b&gt;prévient&lt;/b&gt;"));
    assert!(!found.body.contains("<b>prévient</b>"));
    assert!(fake.targets().iter().any(|t| t == "/api/notes?q=quota"));

    // Filtres de type et de tag.
    let by_type = alice.get("/memoire?type=reference").await;
    assert!(by_type.body.contains("Grille de routage"));
    assert!(!by_type.body.contains("Gardien de quota"));
    assert!(
        fake.targets()
            .iter()
            .any(|t| t == "/api/notes?type=reference")
    );
    let by_tag = alice.get("/memoire?tag=quota").await;
    assert!(by_tag.body.contains("Gardien de quota"));
    assert!(!by_tag.body.contains("Profil Rémi"));
    // Un filtre inventé ou mal formé est ignoré : rien d'étrange ne part au service.
    let odd = alice.get("/memoire?type=nimporte&tag=a%2Fb%20c").await;
    assert_eq!(odd.status, StatusCode::OK);
    assert!(
        !fake
            .targets()
            .iter()
            .any(|t| t.contains("nimporte") || t.contains("a%2Fb")),
        "{:?}",
        fake.targets()
    );
    // Aucun résultat.
    let none = alice.get("/memoire?q=zzz").await;
    assert!(none.body.contains("Aucune note ne correspond"));
    // La recherche au fil de la frappe (htmx) répond comme la page.
    let fragment = alice.get_fragment("/memoire?q=quota").await;
    assert!(fragment.body.contains(r#"id="mem-results""#));
    // Les champs restent à 16 px au moins sur écran tactile.
    let css = include_str!("../../static/css/app.css");
    assert!(
        css.contains(".mem-search input {\n    font-size: 16px;")
            || css.contains(".mem-search input {\r\n    font-size: 16px;")
    );
}

#[tokio::test]
async fn la_note_rend_les_liens_wiki_et_nettoie_le_contenu() {
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get("/memoire/n/profil-remi").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let body = &page.body;
    let prose = between(body, r#"<div class="prose mem-prose">"#, "</div>").expect("corps");

    // [[slug]] et [[slug|libellé]] : liens vers la note ; vers soi-même aussi.
    assert!(
        prose.contains(r#"href="/memoire/n/gardien-quota""#),
        "{prose}"
    );
    assert!(prose.contains(r#"href="/memoire/n/grille-routage""#));
    assert!(prose.contains(">la grille</a>"));
    assert!(prose.contains(r#"href="/memoire/n/profil-remi""#));
    // Lien manquant : marqué, non cliquable.
    assert!(prose.contains(r#"<span class="wiki-manquant""#), "{prose}");
    assert!(prose.contains("note-absente"));
    assert!(!body.contains("/memoire/n/note-absente"), "{body}");
    // Dans un code, un lien wiki reste du texte.
    assert!(prose.contains("[[dans-du-code]]"));
    assert!(!prose.contains("/memoire/n/dans-du-code"));

    // Une image distante ne se charge pas : lien en Markdown, adresse retirée
    // en HTML (sinon la page prévient l'auteur de la note de chaque lecture).
    assert!(!prose.contains("<img src=\"https:"), "{prose}");
    assert!(!prose.contains("q.png"), "{prose}");
    assert!(
        prose.contains(r#"<a href="https://tracker.example/p.png""#)
            && prose.contains("[image] pixel"),
        "{prose}"
    );
    // Un <script> dans une note n'est pas exécuté, ni rien d'actif.
    assert!(!body.contains("alert("), "{body}");
    assert!(!body.contains("onerror"));
    assert!(!prose.contains("<script"));

    // Informations : titre, type, tags, date, révision ; liens et rétroliens.
    for expected in [
        "Profil Rémi",
        "Qui est Rémi et comment lui répondre",
        r#"<span class="tag">user</span>"#,
        "#claude",
        "#profil",
        "8 déc.",
        "a1b2c3d4e5f6",
        "Liens sortants · 3",
        "Rétroliens · 1",
        r#"<a href="/memoire/n/grille-routage">Grille de routage</a>"#,
        "manquante",
    ] {
        assert!(body.contains(expected), "{expected} absent : {body}");
    }

    // Un en-tête YAML resté devant le corps ne s'affiche pas comme du texte.
    let other = alice.get("/memoire/n/gardien-quota").await;
    assert_eq!(other.status, StatusCode::OK);
    assert!(other.body.contains("À 95 %, il prévient."));
    assert!(!other.body.contains("description: Le gardien"));
    assert!(other.body.contains("0f0f0f0f0f0f"));

    // Une note inconnue du service : 404. Un slug invalide ne part pas au service.
    assert_eq!(
        alice.get("/memoire/n/inconnue").await.status,
        StatusCode::NOT_FOUND
    );
    let before = fake.seen().len();
    for bad in ["A", "a--b", "a.b", "..%2Fapi"] {
        assert_eq!(
            alice.get(&format!("/memoire/n/{bad}")).await.status,
            StatusCode::NOT_FOUND,
            "{bad}"
        );
    }
    assert_eq!(fake.seen().len(), before, "{:?}", fake.targets());
}

// ---------------------------------------------------------------------
// Graphe
// ---------------------------------------------------------------------

#[tokio::test]
async fn le_graphe_json_et_la_page_du_canvas() {
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    let json_page = alice.get("/memoire/graphe.json").await;
    assert_eq!(json_page.status, StatusCode::OK);
    assert!(
        json_page
            .header("content-type")
            .starts_with("application/json")
    );
    let graph: Value = serde_json::from_str(&json_page.body).unwrap();
    let nodes = graph["noeuds"].as_array().unwrap();
    assert_eq!(nodes.len(), 3);
    for key in ["slug", "title", "type", "degre", "epinglee"] {
        assert!(nodes[0].get(key).is_some(), "{key}");
    }
    assert_eq!(nodes[0]["slug"], "profil-remi");
    // Le graphe dit quelle note est épinglée ; le champ absent vaut faux.
    assert_eq!(nodes[0]["epinglee"], true);
    assert_eq!(nodes[1]["epinglee"], false);
    assert_eq!(nodes[2]["epinglee"], false);
    let edges = graph["aretes"].as_array().unwrap();
    assert_eq!(edges.len(), 6);
    assert_eq!(edges[0], json!(["profil-remi", "gardien-quota"]));
    // Les liens manquants y sont aussi : le canvas les dessine creux.
    assert!(edges.iter().any(|e| e[1] == "note-absente"));

    let page = alice.get("/memoire/graphe").await;
    assert_eq!(page.status, StatusCode::OK);
    let body = &page.body;
    // Le balayage « changer d'espace » ignore tout l'outil, repéré à ses onglets.
    assert!(body.contains("mem-tabs"));
    assert!(include_str!("../../frontend/js/app.js").contains("$(\".mem-tabs\")"));
    for expected in [
        "<canvas",
        "data-memoire-graph",
        r#"data-json="/memoire/graphe.json""#,
        r#"data-note="/memoire/n/""#,
        "3 notes · 3 liens",
        // La bascule 2D / 3D : un vrai bouton, avec son état pour les lecteurs
        // d'écran ; le module l'affiche et la branche.
        r#"<button class="mem-dim" type="button" data-mem-dim aria-pressed="false""#,
        ">2D</span>",
        ">3D</span>",
        // La légende : contour, plein, pointillé (la couleur ne porte plus le type).
        "contour = note",
        "plein = épinglée",
        "pointillé = à écrire",
        // Un seul pied de carte : l'aide écrite par le module, la légende, et
        // le repli sans JavaScript dans un <noscript> (pas de seconde aide).
        r#"<div class="mem-graph-foot">"#,
        r#"<p class="mem-graph-status muted" role="status"></p>"#,
        "<noscript>",
    ] {
        assert!(body.contains(expected), "{expected} absent : {body}");
    }
    // Plus de légende par type, ni de lien compté en double.
    assert!(!body.contains(r#"class="hint""#), "doublon d'aide : {body}");
    assert_eq!(body.matches("liste des notes").count(), 1, "{body}");
    for old in ["note manquante", "mem-ink-project", "62 liens", "6 liens"] {
        assert!(!body.contains(old), "{old} encore là : {body}");
    }
    // Le module est chargé par son adresse avec empreinte, comme pdf.js.
    let script = between(body, r#"data-script=""#, "\"").expect("data-script");
    assert!(script.starts_with("/static/js/memoire."), "{script}");
    let module = alice.get(script).await;
    assert_eq!(module.status, StatusCode::OK);
    assert!(module.header("content-type").starts_with("text/javascript"));
    // Le fichier servi est serré par esbuild : `export{x as mount}`.
    assert!(module.body.contains(" as mount}"));

    // Conforme à la CSP : aucun script ni style en ligne dans la page, et la
    // politique du site n'a pas bougé (`connect-src 'self'`).
    assert!(!body.contains("style=\""), "{body}");
    for tag in body.split("<script").skip(1) {
        let attrs = tag.split('>').next().unwrap();
        assert!(attrs.contains("src="), "script en ligne : {attrs}");
    }
    let csp = page.header("content-security-policy");
    assert!(csp.contains("script-src 'self'") && csp.contains("connect-src 'self'"));
    assert!(!csp.contains("unsafe-inline"));
}

#[tokio::test]
async fn le_graphe_se_rebranche_a_chaque_navigation() {
    // Le comportement navigateur (canvas, htmx) ne se joue pas ici : on vérifie
    // ce que la page promet. Le chargeur est appelé à chaque page, comme celui
    // du PDF, et le module arrête sa boucle quand l'élément quitte la page.
    let app_js = include_str!("../../frontend/js/app.js");
    let on_page = between(app_js, "function onPage()", "function setupPage()").expect("onPage");
    assert!(on_page.contains("memoireGraph();"));
    let loader = between(app_js, "function memoireGraph()", "function limitTabs").expect("loader");
    assert!(loader.contains("import(el.dataset.script)"));
    assert!(loader.contains("module.mount("));

    let module = include_str!("../../frontend/js/memoire.js");
    assert!(module.contains("export function mount(el)"));
    assert!(
        module.contains("isConnected"),
        "la boucle doit s'arrêter hors de la page"
    );
    assert!(module.contains("cancelAnimationFrame"));
    assert!(
        module.contains("getComputedStyle"),
        "couleurs lues sur le thème"
    );
    assert!(module.contains("removeEventListener"));
    // La 3D : choix gardé, rotation lente coupée si mouvement réduit, aucune
    // bibliothèque ni WebGL.
    assert!(module.contains("localStorage"));
    assert!(module.contains("prefers-reduced-motion"));
    assert!(module.contains("data-mem-dim"));
    // La 3D place toutes les notes sur une sphère : départ de Fibonacci, puis
    // reprojection sur la sphère à chaque pas ; les liens y sont des arcs de grand cercle.
    for expected in [
        "sphereRadius",
        "fibonacciPoint",
        "projectOnSphere(p, this.sphereR)",
        "traceArc",
    ] {
        assert!(module.contains(expected), "{expected}");
    }
    // Commandes d'orbite : molette normalisée et pincement du trackpad sans
    // zoom de la page, clic droit sans menu, double-clic qui recadre, glisser
    // qui n'ouvre jamais une note, inclinaison bornée.
    for expected in [
        "deltaMode",
        "ctrlKey",
        "preventDefault",
        "contextmenu",
        "dblclick",
        "PITCH_MAX",
        "CLICK_SLOP",
        "INERTIA",
    ] {
        assert!(module.contains(expected), "{expected}");
    }
    assert!(!module.contains("getContext(\"webgl") && !module.contains("three.js"));
    // La couleur de l'espace est lue à l'exécution, pas écrite en dur.
    assert!(module.contains("mem-ink-"));
    assert!(!module.contains("#b04a0c") && !module.contains("var(--orange)"));
    // Aucune dépendance, aucun style en ligne, aucun code évalué.
    for forbidden in [
        "import ",
        "eval(",
        "new Function",
        ".innerHTML",
        "setAttribute(\"style\"",
        "style.cssText",
    ] {
        // « import(` » n'apparaît pas non plus dans le module.
        assert!(!module.contains(forbidden), "{forbidden}");
    }
}

// ---------------------------------------------------------------------
// Runs
// ---------------------------------------------------------------------

#[tokio::test]
async fn les_runs_se_filtrent_par_compte_et_par_statut() {
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get("/memoire/runs").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let body = &page.body;
    for expected in [
        "Explorer le dépôt",
        "Lancer les tests",
        "12 min",
        "12\u{202f}345 tokens",
        "14 outils",
        "sonnet",
        // L'identifiant d'un run garde son / encodé dans l'adresse de dashu.
        &format!(r#"href="/memoire/runs/{RUN_A_HREF}""#),
        // Filtres : les comptes du quota et les statuts.
        r#"href="/memoire/runs?compte=perso""#,
        "echec",
    ] {
        assert!(body.contains(expected), "{expected} absent : {body}");
    }
    assert!(body.contains("compte=%C3%A9cole"));

    let by_account = alice.get("/memoire/runs?compte=%C3%A9cole").await;
    assert!(by_account.body.contains("Lancer les tests"));
    assert!(!by_account.body.contains("Explorer le dépôt"));
    assert!(
        fake.targets()
            .iter()
            .any(|t| t == "/api/runs?compte=%C3%A9cole"),
        "{:?}",
        fake.targets()
    );
    let by_status = alice.get("/memoire/runs?statut=echec").await;
    assert!(by_status.body.contains("Lancer les tests"));
    assert!(!by_status.body.contains("Explorer le dépôt"));
    let both = alice.get("/memoire/runs?compte=perso&statut=echec").await;
    assert!(both.body.contains("Aucun run ne correspond"));
    // Un filtre mal formé est ignoré.
    let before = fake.seen().len();
    let odd = alice.get("/memoire/runs?compte=a%2Fb&statut=x%20y").await;
    assert_eq!(odd.status, StatusCode::OK);
    assert!(
        fake.seen()[before..]
            .iter()
            .all(|s| !s.target.contains("a%2Fb")),
        "{:?}",
        fake.targets()
    );
}

#[tokio::test]
async fn l_onglet_historique_est_actif_et_les_runs_se_paginent() {
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    let overview = alice.get("/memoire/historique").await;
    assert_eq!(overview.status, StatusCode::OK, "{}", overview.body);
    let on = |body: &str, chip: &str| body.contains(&format!(r#"aria-current="true">{chip}</a>"#));
    // Puce Historique + « Vue d'ensemble » ; « Runs » n'est pas allumée.
    assert!(on(&overview.body, "Historique") && on(&overview.body, "Vue d'ensemble"));
    assert!(!on(&overview.body, "Runs") && !on(&overview.body, "Notes"));
    assert!(
        overview
            .body
            .contains("Sous-agents et conversation principale de l'atelier")
    );
    assert!(!overview.body.contains("seulement pour l'instant"));
    assert!(overview.body.contains(r#"aria-label="Historique""#));
    let runs = alice.get("/memoire/runs").await;
    // Puce Historique + « Runs ».
    assert!(on(&runs.body, "Historique") && on(&runs.body, "Runs"));
    assert!(!on(&runs.body, "Vue d'ensemble"));
    let notes = alice.get("/memoire").await;
    assert!(!notes.body.contains(r#"aria-label="Historique""#));
    let run = alice.get(&format!("/memoire/runs/{RUN_A_HREF}")).await;
    assert!(run.body.contains("Historique › Runs"), "{}", run.body);
    assert!(run.body.contains(r#"aria-label="Historique""#));
    for page in [&overview, &runs, &run] {
        assert!(!page.body.contains(r#"style=""#));
        clean("historique", page);
    }

    // Page non pleine : pas de lien.
    assert!(!runs.body.contains("Plus anciens"));
    // Page pleine : le lien garde le filtre et porte l'instant du plus ancien.
    let full = alice.get("/memoire/runs?compte=masse").await;
    let last = 1_790_000_000_i64 - 49;
    let older = format!(r#"href="/memoire/runs?compte=masse&#38;avant={last}""#);
    assert!(
        full.body.contains("Plus anciens") && full.body.contains(&older),
        "{}",
        full.body
    );
    let next = alice
        .get(&format!("/memoire/runs?compte=masse&avant={last}"))
        .await;
    assert!(next.body.contains("Run 50"));
    assert!(!next.body.contains("Run 49"));
    assert!(!next.body.contains("Plus anciens"));
    assert!(
        fake.targets()
            .iter()
            .any(|t| t == &format!("/api/runs?compte=masse&avant={last}")),
        "{:?}",
        fake.targets()
    );
    // Un `avant` mal formé ou nul est ignoré, jamais transmis.
    let before = fake.seen().len();
    for bad in ["abc", "-5", "0", "1e9", "9999999999999999999999"] {
        let page = alice.get(&format!("/memoire/runs?avant={bad}")).await;
        assert_eq!(page.status, StatusCode::OK, "{bad}");
    }
    assert!(
        fake.seen()[before..]
            .iter()
            .all(|s| !s.target.contains("avant")),
        "{:?}",
        fake.targets()
    );
}

/// Combien de fois une chaîne apparaît dans une page.
fn occurrences(body: &str, motif: &str) -> usize {
    body.matches(motif).count()
}

#[tokio::test]
async fn les_courbes_de_quota_ont_leur_tableau_et_le_service_ancien_son_message() {
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    // Service ancien (404) : un message, la page reste là.
    let page = alice.get("/memoire/historique").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(
        page.body
            .contains("disponible après la mise à jour du service"),
        "{}",
        page.body
    );
    assert!(!page.body.contains("hist-courbe-5h"));

    let t = unix_now() - 3 * 3600;
    let point = |compte: &str, fenetre: &str, p: f64, dt: i64| {
        json!({ "compte": compte, "fenetre": fenetre, "pourcentage": p,
                "resets_at": t + 5 * 3600, "releve_at": t + dt })
    };
    fake.set_quota_points(vec![
        point("perso", "five_hour", 10.0, 0),
        point("perso", "five_hour", 35.0, 1800),
        point("perso", "seven_day", 20.0, 0),
        point("perso", "seven_day", 22.0, 1800),
        point("école", "five_hour", 5.0, 600),
    ]);
    let page = alice.get("/memoire/historique").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let body = &page.body;
    assert!(body.contains("Quota des comptes"));
    assert!(
        body.contains(r#"<polyline class="hist-courbe-5h" points=""#),
        "{body}"
    );
    assert!(body.contains(r#"<polyline class="hist-courbe-7j" points=""#));
    // Un seul relevé (école) : pas de ligne, un rond.
    assert!(body.contains(r#"class="hist-courbe-5h-rond""#));
    assert!(body.contains("Tableau des chiffres : perso"));
    assert!(body.contains("Tableau : quota du compte école"));
    assert!(body.contains("<td>35 %</td>") && body.contains("<td>22 %</td>"));
    assert!(!body.contains(r#"style=""#));
    clean("historique", &page);
}

#[tokio::test]
async fn la_vue_d_ensemble_montre_cartes_graphiques_et_tableaux() {
    use dashu::memoire::historique::{Periode, compact, exact, fenetre, pourcent};

    let fake = fake_service().await;
    let aujourdhui = jour_paris(0);
    let lignes = historique_lignes();
    fake.set_stats(lignes.clone(), runs_statistiques(unix_now()));
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get("/memoire/historique").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let body = &page.body;
    // Cartes : 130 runs, un sur dix en échec, durée médiane de 10 minutes.
    assert!(body.contains(r#"class="hist-cartes""#));
    assert!(body.contains("<dd>130</dd>"), "{body}");
    assert!(
        body.contains(&format!("<dd>{}</dd>", pourcent(0.1))),
        "{body}"
    );
    assert!(body.contains("13 sur 130"));
    assert!(body.contains("<dd>10 min</dd>"));
    // Tokens par catégorie : les mêmes chiffres que ceux de l'API, sur 30 jours.
    let (depuis, _) = fenetre(Periode::Trente, unix_now());
    let somme = |champ: &str, jour: Option<i64>| -> i64 {
        lignes
            .iter()
            .filter(|l| l["jour"].as_i64().unwrap() >= depuis)
            .filter(|l| jour.is_none_or(|j| l["jour"] == j))
            .map(|l| l[champ].as_i64().unwrap())
            .sum()
    };
    let entree = somme("entree", None);
    let ecrit = somme("cache_5m", None) + somme("cache_1h", None);
    let lu = somme("cache_lu", None);
    assert!(body.contains(&format!("<dd>{}</dd>", compact(entree))));
    assert!(body.contains(&format!(r#"<dd class="hist-sous">{}</dd>"#, exact(entree))));
    assert!(body.contains(&format!("<dd>{}</dd>", compact(somme("sortie", None)))));
    assert!(body.contains(&format!(
        "dont réflexion {}",
        exact(somme("reflexion", None))
    )));
    assert!(body.contains(&format!("5 min et 1 h : {}", exact(ecrit))));
    assert!(body.contains(&exact(lu)));
    // Taux de cache : cache lu sur toute l'entrée.
    let taux = lu as f64 / (entree + ecrit + lu) as f64;
    assert!(
        body.contains(&format!("<dd>{}</dd>", pourcent(taux))),
        "{body}"
    );
    // Sept graphiques SVG, chacun nommé, chacun avec son tableau.
    assert_eq!(occurrences(body, r#"<svg class="hist-svg""#), 7);
    for svg in body.split(r#"<svg class="hist-svg""#).skip(1) {
        let balise = svg.split('>').next().unwrap();
        assert!(balise.contains(r#"role="img" aria-label=""#), "{balise}");
    }
    assert_eq!(occurrences(body, r#"<table class="hist-table">"#), 7);
    assert_eq!(occurrences(body, "<details"), 7);
    for titre in [
        "Tokens par jour",
        "Coût estimé par jour",
        "Les 10 runs les plus chers",
        "Runs par jour",
        "Par modèle",
        "Par compte",
        "Par type d&#39;agent",
        "Par effort",
    ] {
        assert!(body.contains(titre), "{titre}");
    }
    assert!(body.contains(r#"aria-label="Tokens par jour, du "#));
    // Les trois catégories dessinées ; le cache lu n'est pas une barre.
    for classe in [
        "hist-entree",
        "hist-sortie",
        "hist-cache-ecrit",
        "hist-runs",
    ] {
        assert!(
            body.contains(&format!(r#"<rect class="{classe}""#)),
            "{classe}"
        );
    }
    assert!(!body.contains(r#"<rect class="hist-cache-lu""#));
    // Le tableau par jour porte les chiffres du dernier jour, et 30 jours.
    let aujourd = somme("entree", Some(aujourdhui));
    assert!(
        body.contains(&format!("<td>{}</td>", exact(aujourd))),
        "{body}"
    );
    let tableau = between(body, "Tableau : tokens par jour", "</table>").expect("tableau");
    assert_eq!(occurrences(tableau, "<tr>"), 31);
    // Les barres horizontales : un modèle, un compte, un agent.
    assert!(body.contains(r#"<th scope="row">opus</th>"#));
    assert!(body.contains(r#"<th scope="row">école</th>"#));
    assert!(body.contains(r#"<th scope="row">testeur</th>"#));
    assert!(body.contains(r#"<title>sonnet : entrée "#));
    // Le texte venu des hooks est échappé, dans la page comme dans les <title>.
    assert!(!body.contains("<script>alert('hist')"), "{body}");
    assert!(body.contains("&#60;script&#62;alert(&#39;hist&#39;)"));
    // Ni style en ligne, ni script ajouté, ni jeton.
    assert!(!body.contains(r#"style=""#));
    assert!(
        !between(body, "<main", "</main>")
            .unwrap()
            .contains("<script")
    );
    clean("vue d'ensemble", &page);
    // Les choix de période et de compte sont des liens ; 30 j est le choix actif.
    assert!(body.contains(r#"aria-current="true">30 j</a>"#));
    assert!(body.contains(r#"aria-current="true">Tous</a>"#));
    assert!(body.contains(r#"href="/memoire/historique?periode=7""#));
    assert!(body.contains(r#"href="/memoire/historique?periode=90""#));
    assert!(body.contains(r#"href="/memoire/historique" aria-current="true">30 j</a>"#));
    assert!(body.contains(r#"href="/memoire/historique?compte=perso""#));
    assert!(body.contains(r#"href="/memoire/historique?compte=%C3%A9cole""#));

    // Un appel pour l'usage (aucun filtre de compte envoyé), trois pages de
    // runs (50, 50, 30), puis plus rien : le cache de 60 secondes sert la suite.
    let appels = fake.targets();
    let usage: Vec<&String> = appels
        .iter()
        .filter(|t| t.starts_with("/api/historique"))
        .collect();
    assert_eq!(usage.len(), 1, "{appels:?}");
    // La fenêtre est faite de jours de Paris : de minuit à minuit.
    assert!(usage[0].starts_with(&format!(
        "/api/historique?depuis={depuis}&jusqua={}",
        jour_paris(-1)
    )));
    assert!(!usage[0].contains("compte="));
    let pages: Vec<&String> = appels
        .iter()
        .filter(|t| t.starts_with("/api/runs"))
        .collect();
    assert_eq!(pages.len(), 3, "{appels:?}");
    assert_eq!(pages[0], "/api/runs");
    assert!(pages[1].starts_with("/api/runs?avant=") && pages[2].starts_with("/api/runs?avant="));
    let avant = appels.len();

    // 7 jours, un compte : filtré ici même, sans rappeler le service.
    let sept = alice
        .get("/memoire/historique?periode=7&compte=perso")
        .await;
    assert_eq!(sept.status, StatusCode::OK);
    assert_eq!(fake.targets().len(), avant, "{:?}", fake.targets());
    assert!(sept.body.contains(r#"aria-current="true">7 j</a>"#));
    assert!(sept.body.contains(r#"aria-current="true">perso</a>"#));
    assert!(
        sept.body
            .contains(r#"href="/memoire/historique?periode=90&#38;compte=perso""#),
        "{}",
        sept.body
    );
    assert_eq!(occurrences(&sept.body, r#"<svg class="hist-svg""#), 7);
    let tableau = between(&sept.body, "Tableau : tokens par jour", "</table>").unwrap();
    assert_eq!(occurrences(tableau, "<tr>"), 8);
    // Le compte « perso » n'a ni opus ni l'agent du script.
    assert!(!sept.body.contains(r#"<th scope="row">opus</th>"#));
    assert!(sept.body.contains(r#"<th scope="row">haiku</th>"#));
    // Seuls les runs de « perso » sur 7 jours : 65 runs de 130, 56 d'entre
    // eux dans les 7 derniers jours (un toutes les 3 h), à un ou deux près
    // selon l'heure ; l'important est que « école » en soit exclu.
    let (depuis7, _) = fenetre(Periode::Sept, unix_now());
    let attendus = runs_statistiques(unix_now())
        .iter()
        .filter(|r| r["compte"] == "perso" && r["debut"].as_i64().unwrap() >= depuis7)
        .count();
    assert!(
        sept.body.contains(&format!("<dd>{attendus}</dd>")),
        "{}",
        sept.body
    );

    // Paramètres invalides : les valeurs par défaut, sans erreur ni écho.
    for adresse in [
        "/memoire/historique?periode=14",
        "/memoire/historique?periode=",
        "/memoire/historique?periode=%3Cscript%3E&compte=%3Cscript%3Ealert(1)%3C/script%3E",
        "/memoire/historique?periode=30&compte=inconnu",
        "/memoire/historique?periode=9999999999999999999999",
    ] {
        let page = alice.get(adresse).await;
        assert_eq!(page.status, StatusCode::OK, "{adresse}");
        assert!(
            page.body.contains(r#"aria-current="true">30 j</a>"#),
            "{adresse}"
        );
        assert!(!page.body.contains("<script>alert(1)"), "{adresse}");
        assert!(!page.body.contains(r#"style=""#), "{adresse}");
        clean(adresse, &page);
    }
    let inconnu = alice.get("/memoire/historique?compte=inconnu").await;
    assert!(inconnu.body.contains(r#"aria-current="true">Tous</a>"#));
}

/// Une ligne de `/api/historique` d'aujourd'hui, avec de vrais identifiants de
/// modèle (la table des tarifs les reconnaît).
fn ligne_prix(modele: &str, palier: &str, usage: Value) -> Value {
    let mut l = json!({
        "jour": jour_paris(0), "modele": modele, "palier": palier,
        "compte": "perso", "agent": "testeur", "effort": "medium", "statut": "ok",
        "runs": 1, "duree": 60, "outils": 1, "messages": 1, "entree": 0, "sortie": 0,
        "reflexion": 0, "cache_5m": 0, "cache_1h": 0, "cache_lu": 0, "recherches_web": 0
    });
    for (cle, v) in usage.as_object().unwrap() {
        l[cle] = v.clone();
    }
    l
}

/// Un run chiffrable : `sortie` tokens de sortie, au modèle donné.
fn run_prix(i: i64, modele: &str, titre: &str, sortie: i64) -> Value {
    let debut = unix_now() - 600 - i * 60;
    json!({
        "id": format!("2026-12-12/{i:06}-prix"), "compte": "perso", "agent_type": "testeur",
        "modele": modele, "effort": "medium", "titre": titre, "statut": "ok",
        "debut": debut, "fin": debut + 60, "outils": 1, "tokens": sortie,
        "usage": { "messages": 1, "sortie": sortie }
    })
}

const ETIQUETTE_PRIX: &str = "Valeur estimée au tarif de l'API (tarifs du 12 décembre 2026) : les comptes Pro sont un abonnement, rien de cela n'est facturé.";

#[tokio::test]
async fn les_prix_estimes_cartes_graphique_top_10_et_etiquette() {
    use dashu::memoire::historique::exact;

    let fake = fake_service().await;
    let lignes = vec![
        // Sonnet 5.5 : 1 M d'entrée à 2 $ et 1 M de sortie à 10 $ = 12 $.
        ligne_prix(
            "claude-sonnet-5-5",
            "standard",
            json!({ "entree": 1_000_000, "sortie": 1_000_000 }),
        ),
        // Haiku 5.5 au palier long : 1 M d'entrée à 0,50 $ et 1 M de cache lu à 0,05 $.
        ligne_prix(
            "claude-haiku-5-5-20260101",
            "long",
            json!({ "entree": 1_000_000, "cache_lu": 1_000_000 }),
        ),
        // Opus 5.5 : 0,5 M de sortie à 20 $ et 100 recherches à 0,01 $ = 11 $.
        ligne_prix(
            "claude-opus-5-5",
            "standard",
            json!({ "sortie": 500_000, "recherches_web": 100 }),
        ),
        // Sans tarif : ses tokens sont comptés à part, hors du coût.
        ligne_prix(
            "modele-inconnu",
            "standard",
            json!({ "entree": 1_000, "sortie": 234 }),
        ),
    ];
    // 12 runs de plus en plus chers (Sonnet 5.5 : 10 $ le million de sortie),
    // un modèle sans tarif, un run sans usage, et un titre qui porte du HTML.
    let mut runs: Vec<Value> = (1..=12)
        .map(|i| run_prix(i, "claude-sonnet-5-5", &format!("Run {i}"), i * 100_000))
        .collect();
    runs.push(run_prix(
        13,
        "claude-sonnet-5-5",
        "<img src=x onerror=alert(1)>",
        1_300_000,
    ));
    runs.push(run_prix(14, "modele-inconnu", "Sans tarif", 99_000_000));
    let mut sans_usage = run_prix(15, "claude-sonnet-5-5", "Sans usage", 1);
    sans_usage.as_object_mut().unwrap().remove("usage");
    runs.push(sans_usage);
    fake.set_stats(lignes, runs);
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get("/memoire/historique").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let body = &page.body;
    // L'étiquette, une fois par page au moins.
    assert!(body.contains(ETIQUETTE_PRIX), "{body}");
    // 12 + 0,55 + 11 = 23,55 $ ; 1 234 tokens sans tarif ; 15 runs.
    assert!(body.contains("<dd>23,55 $</dd>"), "{body}");
    assert!(body.contains(&format!("{} tokens non chiffrés", exact(1_234))));
    assert!(body.contains("<dt>Coût moyen par run</dt>"));
    assert!(body.contains("<dd>1,57 $</dd>"), "{body}");
    // Le graphique de coût : un SVG nommé, sa légende, son tableau.
    assert!(
        body.contains(r#"aria-label="Coût estimé par jour, du "#),
        "{body}"
    );
    let cout = between(body, "Tableau : coût estimé par jour", "</table>").expect("tableau");
    assert_eq!(occurrences(cout, "<tr>"), 31);
    for modele in [
        "claude-sonnet-5-5",
        "claude-opus-5-5",
        "claude-haiku-5-5-20260101",
    ] {
        assert!(
            cout.contains(&format!(r#"<th scope="col">{modele}</th>"#)),
            "{cout}"
        );
    }
    assert!(cout.contains("<td>12,00 $</td>") && cout.contains("<td>11,00 $</td>"));
    assert!(cout.contains("<td>0,55 $</td>"));
    assert!(body.contains(r#"<rect class="hist-m1""#));
    // La répartition par modèle porte le coût, « sans tarif » pour l'inconnu.
    let par_modele = between(body, "Tableau : tokens par modèle", "</table>").expect("tableau");
    assert!(par_modele.contains("<th scope=\"col\">Coût estimé</th>"));
    assert!(par_modele.contains("<td>12,00 $</td>"), "{par_modele}");
    assert!(par_modele.contains("<td>sans tarif</td>"), "{par_modele}");
    // Les 10 runs les plus chers : du plus cher (13 : 13 $) au 4e (4 : 4 $),
    // sans le run sans tarif, ni le run sans usage.
    let chers = between(body, r#"<ol class="hist-chers">"#, "</ol>").expect("top 10");
    assert_eq!(occurrences(chers, "<li>"), 10, "{chers}");
    let ordre: Vec<usize> = ["13,00 $", "12,00 $", "11,00 $", "10,00 $", "1,00 $"]
        .iter()
        .filter_map(|c| chers.find(&format!(r#"<span class="hist-cher-cout">{c}</span>"#)))
        .collect();
    assert_eq!(ordre.len(), 4, "{chers}");
    assert!(ordre.windows(2).all(|w| w[0] < w[1]));
    assert!(
        chers.contains(r#"href="/memoire/runs/2026-12-12/000012-prix""#),
        "{chers}"
    );
    assert!(!chers.contains("Run 1<") && !chers.contains("Run 2<") && !chers.contains("Run 3<"));
    assert!(!chers.contains("Sans tarif") && !chers.contains("Sans usage"));
    assert!(body.contains("chiffré avec le modèle du run"));
    // Le HTML d'un titre est échappé, jamais écrit tel quel.
    assert!(!body.contains("<img src=x"), "{body}");
    assert!(
        body.contains("&#60;img src=x onerror=alert(1)&#62;"),
        "{chers}"
    );
    assert!(!body.contains(r#"style=""#));
    clean("prix", &page);

    // Un seul compte : « perso » a tout ; un modèle sans tarif seul : un tiret.
    let seul = alice
        .get("/memoire/historique?periode=7&compte=perso")
        .await;
    assert!(seul.body.contains("<dd>23,55 $</dd>"));

    // La liste des runs : le coût de chaque run, « sans tarif » pour l'inconnu,
    // et l'étiquette ; le run sans usage n'en a pas.
    let liste = alice.get("/memoire/runs").await;
    assert_eq!(liste.status, StatusCode::OK);
    assert!(
        liste.body.contains(" · 13,00 $ · testeur"),
        "{}",
        liste.body
    );
    assert!(liste.body.contains(" · sans tarif · testeur"));
    assert!(liste.body.contains(ETIQUETTE_PRIX));
    assert!(!liste.body.contains(r#"style=""#));
    clean("liste des runs", &liste);

    // Un run : son coût estimé et l'étiquette ; sans usage, ni l'un ni l'autre.
    let un = alice.get("/memoire/runs/2026-12-12/000007-prix").await;
    assert_eq!(un.status, StatusCode::OK, "{}", un.body);
    assert!(un.body.contains("coût estimé 7,00 $"), "{}", un.body);
    assert!(un.body.contains(ETIQUETTE_PRIX));
    let inconnu = alice.get("/memoire/runs/2026-12-12/000014-prix").await;
    assert!(inconnu.body.contains("coût estimé sans tarif"));
    let sans = alice.get("/memoire/runs/2026-12-12/000015-prix").await;
    assert_eq!(sans.status, StatusCode::OK);
    assert!(!sans.body.contains("coût estimé") && !sans.body.contains("Valeur estimée"));
    // Le service n'a reçu que des GET.
    assert!(fake.seen().iter().all(|s| s.method == "GET"));
}

/// Un run à deux modèles (Opus 5.5 et Haiku 5.5 au palier long), avec ou sans
/// le détail par (modèle, palier) que rend le service à jour.
fn run_deux_modeles(avec_detail: bool) -> Value {
    let m = 1_000_000_i64;
    let ligne = |modele: &str, palier: &str| json!({ "modele": modele, "palier": palier, "messages": 1, "entree": m, "sortie": m });
    let mut run = run_prix(1, "claude-opus-5-5", "Deux modèles", 2 * m);
    run["usage"] = json!({ "messages": 2, "entree": 2 * m, "sortie": 2 * m });
    if avec_detail {
        run["usage_modeles"] = json!([
            ligne("claude-haiku-5-5", "long"),
            ligne("claude-opus-5-5", "standard"),
        ]);
    }
    run
}

#[tokio::test]
async fn le_cout_d_un_run_a_plusieurs_modeles_est_exact_et_se_replie_sur_un_service_ancien() {
    // Opus 5.5 : 4 $ + 20 $ ; Haiku 5.5 au palier long : 0,50 $ + 2,50 $ = 27 $.
    // Les totaux au prix d'Opus (le modèle du run) donneraient 48 $.
    for (avec_detail, attendu, note) in [
        (true, "27,00 $", "Chaque run est chiffré ligne à ligne"),
        (
            false,
            "48,00 $",
            "ne détaille pas encore l'usage par modèle",
        ),
    ] {
        let fake = fake_service().await;
        fake.set_stats(vec![], vec![run_deux_modeles(avec_detail)]);
        let app = app_with(&fake.base).await;
        let mut alice = app.logged_in(ALICE).await;

        // Le top 10 de la vue d'ensemble.
        let page = alice.get("/memoire/historique").await;
        assert_eq!(page.status, StatusCode::OK, "{}", page.body);
        let chers = between(&page.body, r#"<ol class="hist-chers">"#, "</ol>").expect("top 10");
        assert!(
            chers.contains(&format!(r#"<span class="hist-cher-cout">{attendu}</span>"#)),
            "{chers}"
        );
        assert!(page.body.contains(note), "{}", page.body);
        assert!(!page.body.contains(r#"style=""#));
        // La liste des runs et la page du run : le même coût.
        let liste = alice.get("/memoire/runs").await;
        assert!(
            liste.body.contains(&format!(" · {attendu} · testeur")),
            "{}",
            liste.body
        );
        assert!(!liste.body.contains(r#"style=""#));
        let un = alice.get("/memoire/runs/2026-12-12/000001-prix").await;
        assert_eq!(un.status, StatusCode::OK, "{}", un.body);
        assert!(
            un.body.contains(&format!("coût estimé {attendu}")),
            "{}",
            un.body
        );
        assert!(!un.body.contains(r#"style=""#));
        clean("deux modèles", &un);
    }
}

#[tokio::test]
async fn les_jours_de_l_historique_sont_ceux_de_paris() {
    // Un service à jour : ses jours sont des minuits de Paris. Aujourd'hui est
    // la dernière colonne, quelle que soit l'heure UTC ; plus de mention UTC.
    let fake = fake_service().await;
    let aujourdhui = jour_paris(0);
    let mut ligne = ligne_prix(
        "claude-sonnet-5-5",
        "standard",
        json!({ "entree": 777_000 }),
    );
    ligne["jour"] = json!(aujourdhui);
    let mut hier = ligne.clone();
    hier["jour"] = json!(jour_paris(1));
    hier["entree"] = json!(111_000);
    fake.set_stats(vec![ligne, hier], vec![]);
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/memoire/historique?periode=7").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(!page.body.contains("UTC"), "{}", page.body);
    let tableau = between(&page.body, "Tableau : tokens par jour", "</table>").expect("tableau");
    let lignes: Vec<&str> = tableau.split("<tr>").collect();
    // En-tête, puis 7 jours : l'avant-dernier porte 111 000, le dernier 777 000.
    assert_eq!(lignes.len(), 1 + 1 + 7, "{tableau}");
    assert!(lignes[8].contains(&dashu::memoire::historique::exact(777_000)));
    assert!(lignes[7].contains(&dashu::memoire::historique::exact(111_000)));
    let appels = fake.targets();
    let appel = appels
        .iter()
        .find(|t| t.starts_with("/api/historique"))
        .unwrap();
    let (depuis, jusqua) =
        dashu::memoire::historique::fenetre(dashu::memoire::historique::Periode::Sept, unix_now());
    assert!(
        appel.contains(&format!("jusqua={jusqua}")) && appel.contains(&format!("depuis={depuis}")),
        "{appel}"
    );
    assert_eq!(jusqua, jour_paris(-1));
}

#[tokio::test]
async fn la_liste_des_runs_sans_usage_n_a_ni_prix_ni_etiquette() {
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;
    let liste = alice.get("/memoire/runs").await;
    assert_eq!(liste.status, StatusCode::OK);
    assert!(!liste.body.contains("Valeur estimée") && !liste.body.contains(" $"));
}

#[tokio::test]
async fn la_conversation_principale_compte_dans_les_tokens_pas_dans_les_runs() {
    use dashu::memoire::historique::exact;

    let fake = fake_service().await;
    let aujourdhui = jour_paris(0);
    let mut lignes = historique_lignes();
    let sans = {
        fake.set_stats(lignes.clone(), runs_statistiques(unix_now()));
        let app = app_with(&fake.base).await;
        let mut alice = app.logged_in(ALICE).await;
        alice.get("/memoire/historique").await.body
    };
    // Une ligne de la conversation principale : 7 654 321 tokens de sortie.
    lignes.push(json!({
        "jour": aujourdhui, "modele": "sonnet", "palier": "standard", "compte": "perso",
        "agent": "principal", "effort": "", "statut": "ok", "runs": 1, "duree": 0, "outils": 0,
        "messages": 3, "entree": 11, "sortie": 7_654_321, "reflexion": 0, "cache_5m": 0,
        "cache_1h": 0, "cache_lu": 0, "recherches_web": 0
    }));
    fake.set_stats(lignes, runs_statistiques(unix_now()));
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;
    let avec = alice.get("/memoire/historique").await.body;
    // Les runs, les échecs et la durée médiane restent ceux des sous-agents.
    for carte in ["<dd>130</dd>", "13 sur 130", "<dd>10 min</dd>"] {
        assert!(sans.contains(carte) && avec.contains(carte), "{carte}");
    }
    // Les tokens et la répartition par agent montrent la conversation principale.
    assert!(!sans.contains(&exact(7_654_321)));
    assert!(avec.contains(&exact(7_654_321)), "{avec}");
    assert!(avec.contains("conversation principale comprise"));
}

#[tokio::test]
async fn la_vue_d_ensemble_sans_donnee_et_avec_un_service_ancien() {
    // Aucun chiffre : un message, pas de graphique vide ni de division par zéro.
    let fake = fake_service().await;
    fake.set_stats(vec![], vec![]);
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/memoire/historique").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("Aucune donnée sur cette période"));
    assert!(!page.body.contains("hist-svg") && !page.body.contains("NaN"));
    assert!(
        page.body
            .contains("Sous-agents et conversation principale de l'atelier")
    );

    // Un service d'avant l'historique répond 404 : la page le dit.
    let fake = fake_service().await;
    fake.refuse("/api/historique", 404);
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/memoire/historique").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(
        page.body
            .contains("Statistiques indisponibles : service mémoire à mettre à jour"),
        "{}",
        page.body
    );
    // Les onglets restent là, et rien d'autre n'est cassé.
    assert!(page.body.contains(r#"aria-label="Historique""#));
    assert!(!page.body.contains("hist-svg"));
    clean("service ancien", &page);
    assert_eq!(alice.get("/memoire/runs").await.status, StatusCode::OK);
}

#[tokio::test]
async fn le_detail_d_un_run_montre_le_rapport_et_les_captures() {
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get(&format!("/memoire/runs/{RUN_A_HREF}")).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let body = &page.body;
    for expected in [
        "Explorer le dépôt",
        "<strong>ok</strong>",
        "explorateur",
        "sonnet",
        "durée 12 min",
        // Les captures passent par dashu, jamais par le service.
        &format!(r#"src="/memoire/runs/{RUN_A_HREF}/fichiers/001.png""#),
    ] {
        assert!(body.contains(expected), "{expected} absent : {body}");
    }
    // Le rapport est nettoyé ; seules les images sont montrées.
    assert!(!body.contains("alert("), "{body}");
    // Aucune image distante dans le rapport : un lien, ou rien.
    assert!(!body.contains("<img src=\"https://tracker"), "{body}");
    assert!(!body.contains("s.png"), "{body}");
    assert!(body.contains("[image] pixel"), "{body}");
    assert!(!body.contains("run.md") && !body.contains("transcript"));
    assert!(!body.contains("/memoire/n/pas-un-lien-wiki"));
    // Le service a reçu l'identifiant en deux morceaux de chemin.
    assert!(
        fake.targets()
            .iter()
            .any(|t| t == &format!("/api/runs/{RUN_A_HREF}")),
        "{:?}",
        fake.targets()
    );

    // Un run absent : 404 ; un identifiant mal formé ne part pas au service.
    assert_eq!(
        alice
            .get("/memoire/runs/2026-01-01/000000-nul")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let before = fake.seen().len();
    for bad in ["x", "a/b/c", "../..", "a/..", "/b", "a%2Fb", "a/b%20c"] {
        assert_eq!(
            alice.get(&format!("/memoire/runs/{bad}")).await.status,
            StatusCode::NOT_FOUND,
            "{bad}"
        );
    }
    assert_eq!(fake.seen().len(), before, "{:?}", fake.targets());
}

#[tokio::test]
async fn les_fichiers_des_runs_sont_relayes_isoles_et_jamais_en_html() {
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    let file = alice
        .get(&format!("/memoire/runs/{RUN_A_HREF}/fichiers/001.png"))
        .await;
    assert_eq!(file.status, StatusCode::OK);
    assert_eq!(file.bytes, png());
    assert_eq!(file.header("content-type"), "image/png");
    assert!(file.header("content-disposition").starts_with("attachment"));
    assert!(file.header("content-disposition").contains("001.png"));
    assert_eq!(file.header("x-content-type-options"), "nosniff");
    // Isolé : même s'il était ouvert comme une page, rien ne s'exécute.
    assert_eq!(
        file.header("content-security-policy"),
        "default-src 'none'; sandbox"
    );
    assert_eq!(file.header("cache-control"), "private, no-store");

    // Jamais du HTML, ni un type qu'on ne montre pas : 404.
    for name in ["piege.png", "inconnu.png"] {
        let response = alice
            .get(&format!("/memoire/runs/{RUN_A_HREF}/fichiers/{name}"))
            .await;
        assert_eq!(response.status, StatusCode::NOT_FOUND, "{name}");
        assert!(!response.body.contains("alert(1)"), "{name}");
    }
    // Un nom qui n'est pas celui d'une image (rapport, transcription, GIF…)
    // n'est même pas demandé au service.
    let before = fake.seen().len();
    for name in [
        "run.md",
        "transcript.jsonl",
        "transcript.jsonl.gz",
        "page.html",
        "001.gif",
        "sans-extension",
    ] {
        let response = alice
            .get(&format!("/memoire/runs/{RUN_A_HREF}/fichiers/{name}"))
            .await;
        assert_eq!(response.status, StatusCode::NOT_FOUND, "{name}");
    }
    assert_eq!(fake.seen().len(), before, "{:?}", fake.targets());
    // Un nom hors règle (`..`, majuscules, barre) ne part pas au service.
    let before = fake.seen().len();
    for bad in [
        "..",
        "..%2F..%2Fetc",
        "A.png",
        "a%2Fb.png",
        ".png",
        "a..png",
    ] {
        let response = alice
            .get(&format!("/memoire/runs/{RUN_A_HREF}/fichiers/{bad}"))
            .await;
        assert_eq!(response.status, StatusCode::NOT_FOUND, "{bad}");
    }
    assert_eq!(fake.seen().len(), before, "{:?}", fake.targets());
}

// ---------------------------------------------------------------------
// Quota et bandeau du gardien
// ---------------------------------------------------------------------

#[tokio::test]
async fn le_quota_par_compte_et_cumule() {
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get("/memoire/quota").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let body = &page.body;
    for expected in [
        // Par compte : barres de 5 h et de 7 jours.
        "perso",
        "école",
        r#"<progress class="mem-bar" value="62" max="100""#,
        r#"<progress class="mem-bar" value="30" max="100""#,
        r#"<progress class="mem-bar" value="40" max="100""#,
        "5 heures",
        "7 jours",
        "remise à zéro",
        // L'âge de chaque relevé (le faux service les date de 20 s).
        "relevé il y a 2", // 20 s, ou 21 selon la seconde
        // Rythme : à mi-fenêtre 50 %, un compte à 62 % est en avance de 12 points.
        "en avance de 12 points",
        "en retard de 20 points",
        // Cumulé : (62 + 30) / 2 = 46 contre un rythme de 50.
        "Les deux comptes, cumulé",
        "46 %",
        "en retard de 4 points",
        // Compte conseillé : celui qui a le plus de retard.
        "compte conseillé",
        "Compte conseillé : école",
    ] {
        assert!(body.contains(expected), "{expected} absent : {body}");
    }
    // Hors alerte : pas de bandeau.
    assert!(!body.contains("data-mem-banner"));
    // Les barres sont des attributs, pas des styles en ligne.
    assert!(!body.contains("style=\""));

    // Le quota est gardé 60 secondes : plusieurs pages, un seul appel.
    alice.get("/memoire").await;
    alice.get("/memoire/runs").await;
    alice.get("/memoire/quota").await;
    let calls = fake.targets().iter().filter(|t| *t == "/api/quota").count();
    assert_eq!(calls, 1, "{:?}", fake.targets());
}

#[tokio::test]
async fn le_bandeau_previent_a_95_et_dit_ou_basculer_a_98() {
    for (level, five, message, class) in [
        (
            "preparer",
            95.0,
            "Prépare-toi à basculer",
            "mem-banner-preparer",
        ),
        (
            "basculer",
            98.0,
            "Bascule maintenant vers le compte école",
            "mem-banner-basculer",
        ),
    ] {
        let fake = fake_service().await;
        fake.set_quota(quota_alert(level, five, message));
        let app = app_with(&fake.base).await;
        let mut alice = app.logged_in(ALICE).await;

        // En haut de chaque page de l'outil.
        for page in [
            "/memoire",
            "/memoire/n/profil-remi",
            "/memoire/graphe",
            "/memoire/runs",
            "/memoire/runs/2026-12-08/101500-explorateur",
            "/memoire/quota",
        ] {
            let response = alice.get(page).await;
            assert_eq!(response.status, StatusCode::OK, "{page}");
            let body = &response.body;
            assert!(body.contains("data-mem-banner"), "{level} {page}");
            assert!(body.contains(class), "{level} {page}");
            assert!(body.contains(message), "{level} {page} : {body}");
            assert!(body.contains("perso"), "{level} {page}");
            // Le bandeau est avant le titre de la page.
            assert!(
                body.find("data-mem-banner").unwrap() < body.find("Télécharger le vault").unwrap(),
                "{level} {page}"
            );
            clean(page, &response);
        }
        // Un seul appel au service pour tout cela : le quota est en cache.
        let calls = fake.targets().iter().filter(|t| *t == "/api/quota").count();
        assert_eq!(calls, 1, "{level} : {:?}", fake.targets());
        // Pas de bandeau hors de l'outil.
        let home = alice.get("/").await;
        assert!(!home.body.contains("data-mem-banner"));
        // Le conseil (hors alerte) cède la place au bandeau.
        assert!(
            !alice
                .get("/memoire/quota")
                .await
                .body
                .contains("Compte conseillé :")
        );
    }
}

// ---------------------------------------------------------------------
// Vault
// ---------------------------------------------------------------------

#[tokio::test]
async fn le_vault_se_telecharge_en_zip() {
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    let zip = alice.get("/memoire/vault.zip").await;
    assert_eq!(zip.status, StatusCode::OK);
    assert_eq!(zip.header("content-type"), "application/zip");
    assert!(zip.header("content-disposition").starts_with("attachment"));
    assert!(
        zip.header("content-disposition")
            .contains("memoire-vault.zip")
    );
    assert_eq!(zip.header("x-content-type-options"), "nosniff");
    assert_eq!(zip.bytes, vault_zip().await);
    // Un zip qui contient tous les fichiers .md du vault (noms stockés en clair).
    assert_eq!(&zip.bytes[..4], b"PK\x03\x04");
    let text = String::from_utf8_lossy(&zip.bytes);
    for name in [
        "user/profil-remi.md",
        "decision/gardien-quota.md",
        "reference/grille-routage.md",
    ] {
        assert!(text.contains(name), "{name}");
    }
    // Le lien est sur chaque page, hors du chargement par htmx (un téléchargement).
    let page = alice.get("/memoire").await;
    assert!(
        page.body
            .contains(r#"href="/memoire/vault.zip" download hx-boost="false""#)
    );
}

// ---------------------------------------------------------------------
// Service injoignable, lent
// ---------------------------------------------------------------------

#[tokio::test]
async fn service_arrete_memoire_injoignable_et_le_reste_de_dashu_marche() {
    crate::common::captured_logs();
    let base = stopped_service().await;
    let app = app_with(&base).await;
    let mut alice = app.logged_in(ALICE).await;

    for page in [
        "/memoire",
        "/memoire/n/profil-remi",
        "/memoire/graphe",
        "/memoire/runs",
        "/memoire/runs/2026-12-08/101500-explorateur",
        "/memoire/quota",
    ] {
        let started = Instant::now();
        let response = alice.get(page).await;
        // Au plus 5 secondes (le délai de production), l'outil dit pourquoi.
        assert!(started.elapsed() < Duration::from_secs(5), "{page}");
        assert!(
            response.body.contains("Mémoire injoignable"),
            "{page} : {}",
            response.body
        );
        // La page reste dans son habillage : onglets et barre latérale.
        assert!(
            response.body.contains(r#"href="/memoire/historique""#),
            "{page}"
        );
        assert_eq!(response.status, StatusCode::OK, "{page}");
        clean(page, &response);
    }
    // Les données du graphe : une erreur JSON, pas une page.
    let json_page = alice.get("/memoire/graphe.json").await;
    assert_eq!(json_page.status, StatusCode::BAD_GATEWAY);
    let error: Value = serde_json::from_str(&json_page.body).unwrap();
    assert!(
        error["erreur"]
            .as_str()
            .unwrap()
            .contains("Mémoire injoignable")
    );
    // Une capture ou le zip : 503 avec le message.
    for page in [
        "/memoire/runs/2026-12-08/101500-explorateur/fichiers/001.png",
        "/memoire/vault.zip",
    ] {
        let response = alice.get(page).await;
        assert_eq!(response.status, StatusCode::SERVICE_UNAVAILABLE, "{page}");
        assert!(response.body.contains("Mémoire injoignable"), "{page}");
    }

    // Le reste de dashu marche : dashboard, notes, réglages, API.
    for page in ["/", "/notes", "/tasks", "/calendar", "/settings"] {
        assert_eq!(alice.get(page).await.status, StatusCode::OK, "{page}");
    }
    let (status, _) = app
        .api(Method::GET, "/api/v1/spaces", None, Some(API_TOKEN))
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn service_lent_le_delai_est_respecte() {
    let fake = fake_service().await;
    fake.slow(Duration::from_secs(4));
    crate::common::captured_logs();
    let app = TestApp::with_memoire(&fake.base, TOKEN, Duration::from_millis(400)).await;
    dashu::registry::grant(&app.state.db, ALICE, "memoire")
        .await
        .unwrap();
    let mut alice = app.logged_in(ALICE).await;
    let id = app.space_id(ALICE, "perso").await;
    alice
        .post(
            &format!("/settings/spaces/{id}/tools/memoire"),
            &[("shown", "1")],
        )
        .await;

    // Les deux appels d'une page (données, quota) partent ensemble : le délai
    // est celui d'un seul, pas leur somme.
    let started = Instant::now();
    let page = alice.get("/memoire").await;
    let elapsed = started.elapsed();
    assert!(page.body.contains("Mémoire injoignable"), "{}", page.body);
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    clean("/memoire", &page);
    // Le reste de dashu n'attend pas le service.
    let started = Instant::now();
    assert_eq!(alice.get("/notes").await.status, StatusCode::OK);
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[tokio::test]
async fn un_refus_du_service_est_dit_sans_secret() {
    let fake = fake_service().await;
    crate::common::captured_logs();
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;
    // Jeton refusé (401) : « Mémoire injoignable : … », sans le jeton.
    fake.refuse("/api/notes", 401);
    let page = alice.get("/memoire").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Mémoire injoignable"), "{}", page.body);
    assert!(page.body.contains("MEMOIRE_TOKEN"));
    clean("401", &page);
    // Le service répond une erreur sans corps lisible : 500.
    fake.refuse("/api/runs", 500);
    let page = alice.get("/memoire/runs").await;
    assert!(page.body.contains("Mémoire injoignable"));
    assert!(page.body.contains("500"));
}

// ---------------------------------------------------------------------
// Lecture seule et jeton
// ---------------------------------------------------------------------

#[tokio::test]
async fn l_outil_n_envoie_que_des_lectures_et_n_a_aucune_route_d_ecriture() {
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;
    for page in PAGES {
        alice.get(page).await;
    }
    // Aucune méthode d'écriture : 404, comme une adresse inconnue, et rien ne
    // part au service.
    let before = fake.seen().len();
    for page in PAGES {
        for response in [
            alice.post(page, &[("slug", "x"), ("body", "y")]).await,
            alice.post_without_csrf(page, &[]).await,
        ] {
            assert!(
                matches!(
                    response.status,
                    StatusCode::NOT_FOUND | StatusCode::FORBIDDEN
                ),
                "{page} : {}",
                response.status
            );
        }
    }
    assert_eq!(fake.seen().len(), before);
    // Que des GET, avec le jeton, et jamais d'en-tête `Origin` (le service le refuse).
    let seen = fake.seen();
    // La vue d'ensemble n'appelle que le quota, déjà en cache.
    assert!(seen.len() >= PAGES.len() - 1);
    for call in &seen {
        assert_eq!(call.method, "GET", "{}", call.target);
        assert_eq!(
            call.authorization,
            format!("Bearer {TOKEN}"),
            "{}",
            call.target
        );
        assert!(!call.has_origin, "{}", call.target);
        assert!(call.target.starts_with("/api/"), "{}", call.target);
    }
    // Aucun formulaire d'écriture dans les pages.
    for page in [
        "/memoire",
        "/memoire/n/profil-remi",
        "/memoire/runs",
        "/memoire/quota",
    ] {
        let body = alice.get(page).await.body;
        let main = between(&body, "<main", "</main>").expect("contenu");
        assert!(!main.contains("method=\"post\""), "{page}");
        assert!(
            !main.contains("hx-post") && !main.contains("hx-delete"),
            "{page}"
        );
        assert!(!main.contains("<textarea"), "{page}");
    }
}

#[tokio::test]
async fn le_jeton_n_est_jamais_expose() {
    let logs = crate::common::captured_logs();
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    assert!(!format!("{:?}", app.state.config).contains(TOKEN));
    assert!(!format!("{:?}", app.state.memoire).contains(TOKEN));
    let mut alice = app.logged_in(ALICE).await;

    let mut responses = Vec::new();
    for path in PAGES.iter().copied().chain([
        "/",
        "/settings",
        "/settings/instance",
        "/settings/espaces",
        "/memoire?q=quota",
        "/memoire/runs?compte=perso",
    ]) {
        responses.push((path.to_string(), alice.get(path).await));
    }
    let catalogue = alice.catalogue("/").await;
    assert!(!catalogue.to_string().contains(TOKEN));
    // Une erreur du service ne le recopie pas non plus.
    fake.refuse("/api/graphe", 403);
    responses.push(("graphe refusé".into(), alice.get("/memoire/graphe").await));
    fake.refuse("/api/graphe", 401);
    responses.push((
        "graphe.json refusé".into(),
        alice.get("/memoire/graphe.json").await,
    ));
    for (what, response) in &responses {
        clean(what, response);
    }

    // Le jeton est bien parti vers le service, dans l'en-tête seulement.
    let seen = fake.seen();
    assert!(seen.len() >= 10, "{} appels", seen.len());
    for call in &seen {
        assert_eq!(
            call.authorization,
            format!("Bearer {TOKEN}"),
            "{}",
            call.target
        );
        assert!(!call.target.contains(TOKEN));
        assert!(!call.target.contains("mem_"));
    }

    // Les journaux parlent de la mémoire, jamais du jeton.
    let logs = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("mémoire"), "journaux vides ?");
    assert!(!logs.contains(TOKEN), "jeton dans les journaux");
    assert!(
        !logs.contains("mem_0123"),
        "début du jeton dans les journaux"
    );
}

// ---------------------------------------------------------------------
// Configuration : les deux variables, ou aucune
// ---------------------------------------------------------------------

#[tokio::test]
async fn la_configuration_veut_les_deux_variables_sans_rien_reveler() {
    let fake = fake_service().await;
    let app = TestApp::by_wizard().await;
    let database_url = app.state.config.database_url.clone();
    let secret = app.state.config.session_secret.clone();
    let load = |extra: Vec<(&'static str, String)>| {
        let database_url = database_url.clone();
        let secret = secret.clone();
        async move {
            let mut pairs = vec![
                ("DATABASE_URL".to_string(), database_url),
                ("SESSION_SECRET".to_string(), secret),
            ];
            pairs.extend(extra.into_iter().map(|(k, v)| (k.to_string(), v)));
            let pairs: Vec<(&str, &str)> = pairs
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            dashu::config::Config::load(&dashu::config::Env::from_pairs(pairs))
                .await
                .map(|(config, _)| config)
        }
    };

    // Aucune des deux : l'outil n'existe pas.
    assert!(load(vec![]).await.unwrap().memoire.is_none());

    // Les deux : réglé, jeton masqué dans le `{:?}`.
    let config = load(vec![
        ("MEMOIRE_URL", fake.base.clone()),
        ("MEMOIRE_TOKEN", TOKEN.to_string()),
    ])
    .await
    .unwrap();
    let memoire = config.memoire.clone().expect("réglé");
    assert_eq!(memoire.url, fake.base);
    assert_eq!(memoire.token, TOKEN);
    assert!(!format!("{config:?}").contains(TOKEN));
    assert!(!format!("{memoire:?}").contains(TOKEN));

    // MEMOIRE_TOKEN_SERVICE : facultatif, validé, masqué, jamais seul.
    assert!(memoire.service_token.is_none());
    let service = format!("mem_{}", "ab".repeat(32));
    let les_deux = || {
        vec![
            ("MEMOIRE_URL", fake.base.clone()),
            ("MEMOIRE_TOKEN", TOKEN.to_string()),
        ]
    };
    let mut avec = les_deux();
    avec.push(("MEMOIRE_TOKEN_SERVICE", service.clone()));
    let config = load(avec).await.unwrap();
    let memoire = config.memoire.clone().unwrap();
    assert_eq!(memoire.service_token.as_deref(), Some(service.as_str()));
    assert!(!format!("{config:?}").contains(&service));
    let mut mauvais = les_deux();
    mauvais.push(("MEMOIRE_TOKEN_SERVICE", "pas-un-jeton".into()));
    let message = format!("{:#}", load(mauvais).await.expect_err("refus"));
    assert!(
        message.contains("MEMOIRE_TOKEN_SERVICE invalide"),
        "{message}"
    );
    let seul = load(vec![("MEMOIRE_TOKEN_SERVICE", service.clone())]).await;
    let message = format!("{:#}", seul.expect_err("refus"));
    assert!(
        message.contains("MEMOIRE_TOKEN_SERVICE demande"),
        "{message}"
    );
    assert!(!message.contains(&service), "{message}");

    // L'une sans l'autre : dashu refuse de démarrer, avec un message clair,
    // sans afficher le jeton.
    for (pairs, missing) in [
        (vec![("MEMOIRE_URL", fake.base.clone())], "MEMOIRE_TOKEN"),
        (vec![("MEMOIRE_TOKEN", TOKEN.to_string())], "MEMOIRE_URL"),
    ] {
        let error = load(pairs).await.expect_err("refus");
        let message = format!("{error:#}");
        assert!(
            message.contains("MEMOIRE_URL et MEMOIRE_TOKEN vont ensemble"),
            "{message}"
        );
        assert!(message.contains(missing), "{message}");
        assert!(!message.contains(TOKEN), "{message}");
    }
    // Un jeton qui ne commence pas par mem_, ou une adresse avec un chemin.
    for (url, token, expected) in [
        (
            fake.base.clone(),
            "pas-un-jeton-de-la-memoire-0123456789",
            "MEMOIRE_TOKEN invalide",
        ),
        (fake.base.clone(), "mem_court", "MEMOIRE_TOKEN invalide"),
        (
            fake.base.clone(),
            "mem_avec des espaces dedans",
            "MEMOIRE_TOKEN invalide",
        ),
        (format!("{}/api", fake.base), TOKEN, "MEMOIRE_URL invalide"),
        ("pas une adresse".to_string(), TOKEN, "MEMOIRE_URL invalide"),
    ] {
        let error = load(vec![
            ("MEMOIRE_URL", url),
            ("MEMOIRE_TOKEN", token.to_string()),
        ])
        .await
        .expect_err("refus");
        let message = format!("{error:#}");
        assert!(message.contains(expected), "{message}");
        assert!(!message.contains(token), "{message}");
    }

    // Relancée avec les deux variables, l'application sert l'outil.
    let restarted = app
        .restarted(&[("MEMOIRE_URL", &fake.base), ("MEMOIRE_TOKEN", TOKEN)])
        .await;
    assert!(restarted.state.memoire.is_some());
    // Et sans, l'outil disparaît.
    let again = restarted.restarted(&[]).await;
    assert!(again.state.memoire.is_none());
}

// ---------------------------------------------------------------------
// Lecture bornée et en continu des réponses du service
// ---------------------------------------------------------------------

#[tokio::test]
async fn une_reponse_plus_grosse_que_le_plafond_est_abandonnee() {
    let fake = fake_service().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;
    // 21 Mio sans taille annoncée (le plafond d'une capture est de 20 Mio) :
    // la lecture s'arrête au plafond, dashu répond « injoignable ».
    let reponse = alice
        .get(&format!("/memoire/runs/{RUN_A_HREF}/fichiers/gros.png"))
        .await;
    assert_eq!(reponse.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        reponse.body.contains("Mémoire injoignable"),
        "{}",
        reponse.body
    );
    assert!(reponse.bytes.len() < 100_000);
}

#[tokio::test]
async fn le_zip_du_vault_est_relaye_en_continu() {
    let fake = fake_service().await;
    fake.zip("continu");
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;
    let zip = alice.get("/memoire/vault.zip").await;
    assert_eq!(zip.status, StatusCode::OK);
    assert_eq!(zip.header("content-type"), "application/zip");
    assert!(zip.header("content-disposition").starts_with("attachment"));
    // Relayé morceau par morceau : aucune taille annoncée, tout est arrivé.
    assert_eq!(zip.header("content-length"), "");
    assert_eq!(zip.bytes.len(), 3 * 1024 * 1024);
    assert!(zip.bytes.iter().all(|b| *b == b'z'));
}

#[tokio::test]
async fn un_zip_coupe_par_le_service_n_est_pas_pris_pour_un_zip_complet() {
    use tokio::io::AsyncReadExt;
    let fake = fake_service().await;
    fake.zip("coupe");
    let mut config = dashu::config::MemoireConfig::new(fake.base.clone(), TOKEN.into());
    config.timeout = TIMEOUT;
    let client = dashu::memoire::client::Memoire::new(&config).unwrap();
    let mut flux = client.vault_zip().await.unwrap();
    let mut recu = Vec::new();
    let fin = flux.read_to_end(&mut recu).await;
    // La fin du flux est une erreur, pas un EOF : le navigateur voit un
    // téléchargement interrompu.
    assert!(fin.is_err(), "{} octets lus sans erreur", recu.len());
}

// ---------------------------------------------------------------------
// Quota : le cumul et le conseil viennent du service
// ---------------------------------------------------------------------

#[tokio::test]
async fn le_quota_prend_le_cumul_et_le_conseil_du_service() {
    let fake = fake_service().await;
    // Le calcul local donnerait 46 % (rythme 50) et conseillerait « école » ;
    // le service dit autre chose, et c'est lui qui est affiché.
    let mut quota = quota_calm();
    quota["cumul"] = json!({ "pourcentage": 70.0, "rythme": 50.0, "ecart": 20.0 });
    quota["conseille"] = json!("perso");
    fake.set_quota(quota);
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/memoire/quota").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let body = &page.body;
    for expected in [
        "Les deux comptes, cumulé",
        "70 %",
        "en avance de 20 points",
        "Compte conseillé : perso",
    ] {
        assert!(body.contains(expected), "{expected} absent : {body}");
    }
    assert!(!body.contains("46 %") && !body.contains("Compte conseillé : école"));
}
