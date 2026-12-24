//! Notes en direct (SPEC, « Notes en temps réel ») : plusieurs personnes
//! écrivent dans la même note et voient les autres taper, avec leur curseur.
//!
//! L'éditeur utilise le module `prosemirror-collab` ; ce fichier en est
//! l'**arbitre**. Pour chaque note ouverte, une « session » (`Room`) garde en
//! mémoire la liste numérotée des modifications (les « étapes » de
//! ProseMirror) depuis l'ouverture, et la renvoie dans le même ordre à tous
//! ceux qui ont la note ouverte. Une étape envoyée sur une version dépassée
//! est ignorée : son auteur reçoit d'abord celles qui lui manquaient, recale
//! les siennes par-dessus, puis les renvoie.
//!
//! Le serveur ne lit jamais le contenu des étapes. Le Markdown reste la seule
//! vérité : la page qui vient d'écrire envoie le Markdown de la note à une
//! version confirmée, et on l'enregistre si cette version est toujours la
//! dernière, avec le même garde-fou de version (`notes.revision`) que
//! l'enregistrement classique.
//!
//! Une page qui se ferme envoie ses derniers mots sans attendre de réponse. Si
//! quelqu'un écrivait au même moment, ils arrivent sur une version dépassée et
//! leur auteur n'est plus là pour les recaler : la session les garde (`Depart`)
//! et les confie à une page encore ouverte, qui les recale à sa place.
//!
//! Une session vit tant que quelqu'un a la note ouverte, plus une minute de
//! grâce (une reconnexion la retrouve). Rien n'est écrit sur le disque en
//! dehors du Markdown.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::extract::ws::{Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, header};
use axum::response::Response;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tokio::sync::mpsc;
use tower_sessions::session::Id;

use super::{TITLE_MAX_CHARS, normalize_newlines};
use crate::AppState;
use crate::appli::editeur::{Cible, canal_ouvert};
use crate::auth::session::{self, Ctx};
use crate::time;
use crate::web::{AppError, AppResult};

/// Taille maximale d'un message reçu (le Markdown d'une longue note y tient).
const MAX_MESSAGE: usize = 1 << 20;
/// Étapes au plus par envoi.
const MAX_STEPS_PER_MESSAGE: usize = 1000;
/// Au-delà, la session repart de la version enregistrée.
const MAX_STEPS: usize = 100_000;
/// Personnes au plus sur une même note.
const MAX_PEERS: usize = 20;
/// Durée de vie d'une session après le départ de la dernière personne.
const GRACE: Duration = Duration::from_secs(60);
/// La même, quand des mots d'une page partie attendent encore quelqu'un pour les
/// recaler : la prochaine ouverture de la note les retrouve.
const GRACE_DEPARTS: Duration = Duration::from_secs(24 * 3600);
/// Mémoire que ces sessions sans personne prennent au plus, toutes réunies (le
/// service a 256 Mo). Au-delà, la dernière quittée ne reste qu'une minute.
const MAX_HELD: usize = 32 * 1024 * 1024;
/// Taille gardée des dernières étapes d'une page : recalées, elles doivent
/// tenir dans un message.
const MAX_DEPART: usize = MAX_MESSAGE / 2;
/// Signe de vie et nouvelle vérification de l'accès. Cloudflare coupe une
/// connexion muette au bout de 100 secondes.
const HEARTBEAT: Duration = Duration::from_secs(30);
/// L'identifiant d'une page (16 caractères), recopié à chaque étape.
const MAX_CLIENT_ID_CHARS: usize = 64;
/// Une position de curseur tient en quelques nombres.
const MAX_CURSOR_CHARS: usize = 200;

/// Les sessions de toutes les notes ouvertes (dans `AppState`).
#[derive(Default)]
pub struct Live {
    rooms: Mutex<HashMap<i64, Room>>,
    next_id: AtomicU64,
}

/// La session d'une note.
struct Room {
    /// Identifie cette session : une page qui se reconnecte sait si elle
    /// retrouve la même (et peut renvoyer ce qui n'était pas parti).
    epoch: String,
    /// Le Markdown de la note à l'ouverture de la session : la version 0.
    base_md: String,
    /// Étapes depuis la version 0, au format JSON de ProseMirror. La version
    /// courante est leur nombre.
    steps: Vec<Value>,
    /// Identifiant de la page qui a envoyé chaque étape.
    client_ids: Vec<Value>,
    title: String,
    /// `notes.revision` après le dernier enregistrement de la session.
    revision: i64,
    saved_md: String,
    saved_title: String,
    peers: HashMap<u64, Peer>,
    /// Derniers mots de pages parties, à recaler, par ancienne connexion.
    departs: BTreeMap<u64, Depart>,
    /// Change à chaque arrivée et à chaque départ : la minute de grâce ne
    /// ferme la session que si personne n'est revenu entre-temps.
    generation: u64,
    /// Un enregistrement à la fois : deux enregistrements simultanés ne se
    /// prennent pas l'un l'autre pour une modification venue d'ailleurs.
    save_lock: Arc<tokio::sync::Mutex<()>>,
}

impl Room {
    fn new(note: &Loaded) -> Self {
        Self {
            epoch: epoch(),
            base_md: note.body_md.clone(),
            steps: Vec::new(),
            client_ids: Vec::new(),
            title: note.title.clone(),
            revision: note.revision,
            saved_md: note.body_md.clone(),
            saved_title: note.title.clone(),
            peers: HashMap::new(),
            departs: BTreeMap::new(),
            generation: 0,
            save_lock: Arc::default(),
        }
    }

    fn version(&self) -> usize {
        self.steps.len()
    }

    /// Personne, mais des mots en attente.
    fn waiting(&self) -> bool {
        self.peers.is_empty() && !self.departs.is_empty()
    }

    /// La mémoire qu'elle prend, à peu près.
    fn weight(&self) -> usize {
        let departs = self.departs.values().flat_map(|d| &d.steps);
        let values = self.steps.iter().chain(&self.client_ids).chain(departs);
        self.base_md.len() + self.saved_md.len() + values.map(weight).sum::<usize>()
    }

    /// Les présents, tels que les pages les affichent.
    fn peers_json(&self) -> Value {
        let mut peers: Vec<_> = self.peers.iter().collect();
        peers.sort_by_key(|(id, _)| **id);
        Value::Array(
            peers
                .into_iter()
                .map(|(id, p)| {
                    json!({
                        "id": id,
                        "name": p.name,
                        "initials": p.initials,
                        "color": p.color,
                        "cursor": p.cursor,
                    })
                })
                .collect(),
        )
    }

    fn send_all(&self, message: &Value) {
        let text = Utf8Bytes::from(message.to_string());
        for peer in self.peers.values() {
            let _ = peer.tx.send(text.clone());
        }
    }

    /// Ajoute des étapes à la suite et les diffuse. Rend la nouvelle version.
    fn append(&mut self, steps: &[Value], client_id: &Value) -> usize {
        let from = self.version();
        let ids = vec![client_id.clone(); steps.len()];
        self.steps.extend_from_slice(steps);
        self.client_ids.extend_from_slice(&ids);
        self.send_all(&json!({
            "type": "steps",
            "from": from,
            "steps": steps,
            "clientIDs": ids,
        }));
        self.version()
    }

    /// Confie à la page `conn` les plus anciens mots en attente. Une page qui ne
    /// connaît pas ce message l'ignore : une autre le recevra. Seule la
    /// première réponse compte (`relayed`).
    fn offer(&self, conn: u64) {
        if let Some((id, depart)) = self.departs.first_key_value()
            && let Some(peer) = self.peers.get(&conn)
        {
            let message = json!({
                "type": "relay",
                "id": id,
                "doc": self.base_md,
                "steps": self.steps,
                "clientIDs": self.client_ids,
                "version": depart.version,
                "clientID": depart.client_id,
                "last": depart.steps,
            });
            let _ = peer.tx.send(Utf8Bytes::from(message.to_string()));
        }
    }

    fn send_others(&self, conn: u64, message: &Value) {
        let text = Utf8Bytes::from(message.to_string());
        for (id, peer) in &self.peers {
            if *id != conn {
                let _ = peer.tx.send(text.clone());
            }
        }
    }
}

/// Une valeur JSON en mémoire : un objet, même petit, réserve onze places.
fn weight(value: &Value) -> usize {
    let content = match value {
        Value::String(text) => text.len(),
        Value::Array(list) => list.iter().map(weight).sum::<usize>(),
        Value::Object(map) => {
            let fields = map.iter().map(|(k, v)| k.len() + weight(v));
            map.len().max(11) * size_of::<(String, Value)>() + fields.sum::<usize>()
        }
        _ => 0,
    };
    size_of::<Value>() + content
}

/// Combien de temps garder la session `note`, que tout le monde a quittée.
fn grace_for(rooms: &HashMap<i64, Room>, note: i64) -> Duration {
    let held: usize = rooms
        .values()
        .filter(|room| room.waiting())
        .map(Room::weight)
        .sum();
    if rooms.get(&note).is_some_and(Room::waiting) && held <= MAX_HELD {
        GRACE_DEPARTS
    } else {
        GRACE
    }
}

/// Une page connectée. Le nom et la couleur viennent du compte, jamais de ce
/// qu'envoie la page.
struct Peer {
    name: String,
    initials: String,
    color: String,
    tx: mpsc::UnboundedSender<Utf8Bytes>,
    cursor: Option<Value>,
    /// Ce qu'elle a envoyé en partant, si une étape d'un autre l'a devancée.
    depart: Option<Depart>,
}

/// Les dernières étapes d'une page, faites sur la version dépassée `version`.
struct Depart {
    user_id: i64,
    version: usize,
    client_id: Value,
    steps: Vec<Value>,
    size: usize,
    /// La suite arrive dans le message suivant.
    more: bool,
}

impl Depart {
    /// Au-delà de `MAX_DEPART`, le début est gardé : il se tient seul.
    fn extend(&mut self, steps: Vec<Value>, more: bool) {
        self.more = more;
        self.size += steps.iter().map(|s| s.to_string().len()).sum::<usize>();
        if self.size <= MAX_DEPART {
            self.steps.extend(steps);
        }
    }
}

/// Qui se connecte.
struct Who {
    user_id: i64,
    /// La session du navigateur : le canal ne vit pas plus longtemps qu'elle.
    session: Option<Id>,
    name: String,
    initials: String,
    color: String,
}

/// La note telle qu'elle est en base.
struct Loaded {
    title: String,
    body_md: String,
    revision: i64,
}

/// Messages envoyés par l'éditeur.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Incoming {
    /// Des étapes faites sur la version `version`. Avec `doc` et `title` (en
    /// quittant la page), c'est aussi un enregistrement de la version obtenue.
    Steps {
        version: usize,
        steps: Vec<Value>,
        #[serde(rename = "clientID")]
        client_id: Value,
        doc: Option<String>,
        title: Option<String>,
        /// En quittant la page : le reste des étapes suit.
        #[serde(default)]
        more: bool,
        /// Les étapes d'une page partie, recalées (réponse au message `relay`).
        relay: Option<u64>,
    },
    /// Position du curseur (`{anchor, head}`), relayée telle quelle.
    Cursor { cursor: Value },
    /// Le titre, à mesure qu'on le tape.
    Title { title: String },
    /// Le Markdown et le titre de la note à la version `version`.
    Save {
        version: usize,
        doc: String,
        title: String,
    },
}

/// Suite de la connexion après un message.
#[derive(PartialEq)]
enum Flow {
    Continue,
    Close,
}

impl Live {
    fn rooms(&self) -> MutexGuard<'_, HashMap<i64, Room>> {
        // Un verrou empoisonné (panique d'une autre tâche) garde des données
        // cohérentes : chaque section critique est courte et sans `await`.
        self.rooms.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Entre dans la session de la note (créée au besoin). Renvoie
    /// l'identifiant de la connexion et le message `init`, ou `None` si la
    /// note a déjà trop de monde.
    fn join(
        &self,
        note: i64,
        who: &Who,
        tx: mpsc::UnboundedSender<Utf8Bytes>,
        loaded: &Loaded,
    ) -> Option<(u64, Utf8Bytes)> {
        let mut rooms = self.rooms();
        let room = rooms.entry(note).or_insert_with(|| Room::new(loaded));
        // Session vide (délai de grâce) mais note modifiée ailleurs depuis, ou
        // effacée et son numéro repris par une autre : elle repart de la base.
        if room.peers.is_empty()
            && (room.revision != loaded.revision || room.saved_md != loaded.body_md)
        {
            *room = Room::new(loaded);
        }
        if room.peers.len() >= MAX_PEERS {
            return None;
        }
        let conn = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        room.peers.insert(
            conn,
            Peer {
                name: who.name.clone(),
                initials: who.initials.clone(),
                color: who.color.clone(),
                tx,
                cursor: None,
                depart: None,
            },
        );
        room.generation += 1;
        let peers = room.peers_json();
        room.send_others(conn, &json!({ "type": "peers", "peers": peers }));
        let init = json!({
            "type": "init",
            "epoch": room.epoch,
            "version": room.version(),
            "doc": room.base_md,
            "steps": room.steps,
            "clientIDs": room.client_ids,
            "title": room.title,
            "revision": room.revision,
            "me": conn,
            "peers": peers,
        });
        room.offer(conn);
        Some((conn, Utf8Bytes::from(init.to_string())))
    }

    /// Quitte la session. La dernière personne partie, la session reste une
    /// minute, le temps d'une reconnexion.
    fn leave(self: &Arc<Self>, note: i64, conn: u64) {
        let mut rooms = self.rooms();
        let Some(room) = rooms.get_mut(&note) else {
            return;
        };
        let Some(peer) = room.peers.remove(&conn) else {
            return;
        };
        if let Some(depart) = peer.depart {
            room.departs.insert(conn, depart);
            if room.departs.len() > MAX_PEERS {
                room.departs.pop_first();
            }
        }
        room.generation += 1;
        if !room.peers.is_empty() {
            let peers = room.peers_json();
            room.send_all(&json!({ "type": "peers", "peers": peers }));
            if let Some(last) = room.peers.keys().max() {
                room.offer(*last);
            }
            return;
        }
        let generation = room.generation;
        let grace = grace_for(&rooms, note);
        let live = Arc::clone(self);
        tokio::spawn(async move {
            tokio::time::sleep(grace).await;
            let mut rooms = live.rooms();
            if rooms
                .get(&note)
                .is_some_and(|r| r.peers.is_empty() && r.generation == generation)
            {
                rooms.remove(&note);
            }
        });
    }

    fn offer(&self, note: i64, conn: u64) {
        if let Some(room) = self.rooms().get(&note) {
            room.offer(conn);
        }
    }

    /// Ferme la session pour tout le monde après lui avoir envoyé `message`.
    /// Les connexions se terminent une fois le message lu.
    fn close_room(&self, note: i64, epoch: &str, message: &Value) {
        let mut rooms = self.rooms();
        if rooms.get(&note).is_some_and(|r| r.epoch == epoch)
            && let Some(room) = rooms.remove(&note)
        {
            room.send_all(message);
        }
    }

    /// Nombre de sessions ouvertes (pour les tests).
    pub fn open_rooms(&self) -> usize {
        self.rooms().len()
    }
}

/// `GET /notes/{id}/live` : ouvre le canal en direct de la note.
pub async fn socket(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> AppResult<Response> {
    // Un GET qui ouvre l'écriture : refusé à un compte dont l'essai est fini.
    if ctx.lecture_seule {
        return Err(AppError::LectureSeule);
    }
    // Sans ce contrôle, une page d'un autre site (même sous dashu.dev)
    // pourrait ouvrir un canal avec le cookie de l'utilisateur.
    if !same_origin(&headers, &state.config.base_url) {
        return Err(AppError::Forbidden);
    }
    let note = load(&state.db, ctx.user.id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let who = Who {
        user_id: ctx.user.id,
        session: ctx.session.id(),
        name: nom_vu(&state, &ctx).await?,
        initials: ctx.user.initials(),
        color: ctx.user.avatar_color.clone(),
    };
    Ok(ws
        .max_message_size(MAX_MESSAGE)
        .on_upgrade(move |socket| run(socket, state, id, who, note)))
}

/// Le nom que voient les autres sur un canal en direct : le prénom, sinon le nom
/// ou le @nom, jamais l'adresse.
pub(crate) async fn nom_vu(state: &AppState, ctx: &Ctx) -> AppResult<String> {
    let user = &ctx.user;
    let first = user.first_name.trim();
    if first.is_empty() {
        Ok(
            crate::spaces::nom_du_compte(&state.db, user.id, &user.first_name, &user.last_name)
                .await?,
        )
    } else {
        Ok(first.to_string())
    }
}

/// L'origine de la page (`Origin`) doit être dashu lui-même : l'hôte de la
/// requête, celui que transmet un proxy, ou celui de `BASE_URL`.
pub(crate) fn same_origin(headers: &HeaderMap, base_url: &str) -> bool {
    let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .and_then(host_of)
    else {
        return false;
    };
    let header_host = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    [
        header_host(header::HOST.as_str()),
        header_host("x-forwarded-host"),
        host_of(base_url),
    ]
    .into_iter()
    .flatten()
    .any(|host| host.eq_ignore_ascii_case(&origin))
}

/// `https://app.dashu.dev` → `app.dashu.dev` ; `http://localhost:3000` →
/// `localhost:3000`.
fn host_of(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    })
}

async fn load(db: &SqlitePool, user: i64, id: i64) -> AppResult<Option<Loaded>> {
    sqlx::query!(
        r#"SELECT title, body_md, revision AS "revision!: i64" FROM notes
           WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)"#,
        id,
        user
    )
    .fetch_optional(db)
    .await?
    .map(|row| {
        let cle = super::cle::cle();
        Ok(Loaded {
            title: cle.titre(id, &row.title)?,
            body_md: cle.texte(id, &row.body_md)?,
            revision: row.revision,
        })
    })
    .transpose()
}

/// La session qui a ouvert le canal vaut-elle toujours ? Une session du site,
/// ou celle de l'éditeur de l'app iPhone, si elle est limitée à cette note :
/// jamais dans `vaut_encore`, que la messagerie partage.
async fn session_ouverte(state: &AppState, who: &Who, note: i64) -> bool {
    session::vaut_encore(state, who.session, who.user_id).await
        || canal_ouvert(state, who.session, who.user_id, Cible::Note(note)).await
}

/// L'accès est revérifié en cours de route : un membre retiré de l'espace, ou
/// une note rangée hors de ses espaces, ferme le canal.
async fn has_access(db: &SqlitePool, user: i64, id: i64) -> bool {
    if !matches!(crate::signalements::suspendu(db, user).await, Ok(false)) {
        return false;
    }
    sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM notes
           WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)"#,
        id,
        user
    )
    .fetch_optional(db)
    .await
    .is_ok_and(|row| row.is_some())
}

fn text(message: &Value) -> Message {
    Message::Text(Utf8Bytes::from(message.to_string()))
}

async fn run(mut socket: WebSocket, state: AppState, note: i64, who: Who, loaded: Loaded) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let Some((conn, init)) = state.live.join(note, &who, tx, &loaded) else {
        let _ = socket.send(text(&json!({ "type": "full" }))).await;
        return;
    };
    if socket.send(Message::Text(init)).await.is_ok() {
        let mut heartbeat = tokio::time::interval(HEARTBEAT);
        heartbeat.tick().await;
        // Un iPhone entré dans un tunnel ne ferme rien : sans signe de vie entre
        // deux battements, son avatar resterait sur la note plusieurs minutes.
        let mut alive = true;
        loop {
            tokio::select! {
                incoming = socket.recv() => {
                    let Some(Ok(message)) = incoming else { break };
                    alive = true;
                    match message {
                        Message::Text(body) => {
                            let flow = handle(&state, note, conn, &who, body.as_str()).await;
                            if flow == Flow::Close {
                                // Laisse partir ce que la session a encore à dire.
                                while let Ok(pending) = rx.try_recv() {
                                    let _ = socket.send(Message::Text(pending)).await;
                                }
                                break;
                            }
                        }
                        Message::Close(_) => break,
                        _ => {}
                    }
                }
                outgoing = rx.recv() => {
                    // `None` : la session a été fermée (conflit, note
                    // supprimée), après avoir envoyé son dernier message.
                    let Some(body) = outgoing else { break };
                    if socket.send(Message::Text(body)).await.is_err() {
                        break;
                    }
                }
                _ = heartbeat.tick() => {
                    if !std::mem::replace(&mut alive, false) {
                        break;
                    }
                    // Sans message : la page se reconnecte si elle a une autre
                    // session valable, et retrouve la note où elle en était.
                    if !session_ouverte(&state, &who, note).await {
                        break;
                    }
                    if !has_access(&state.db, who.user_id, note).await {
                        let _ = socket.send(text(&json!({ "type": "gone" }))).await;
                        break;
                    }
                    // Des mots attendent encore : la page à qui ils étaient
                    // confiés n'a pas su les recaler, ou est partie.
                    state.live.offer(note, conn);
                    if socket.send(Message::Ping(Default::default())).await.is_err() {
                        break;
                    }
                }
            }
        }
    }
    state.live.leave(note, conn);
    let _ = socket.send(Message::Close(None)).await;
}

async fn handle(state: &AppState, note: i64, conn: u64, who: &Who, body: &str) -> Flow {
    // Un message illisible est ignoré : il ne casse pas la session des autres.
    let Ok(message) = serde_json::from_str::<Incoming>(body) else {
        return Flow::Continue;
    };
    // Rien ne s'écrit avec une session coupée ; un curseur n'écrit rien.
    if !matches!(message, Incoming::Cursor { .. }) && !session_ouverte(state, who, note).await {
        return Flow::Close;
    }
    match message {
        Incoming::Steps {
            version,
            steps,
            client_id,
            doc,
            title,
            more,
            relay,
        } => {
            if let Some(id) = relay {
                let end = doc.zip(title);
                return relayed(state, note, conn, who, id, version, steps, end).await;
            }
            if steps.is_empty()
                || steps.len() > MAX_STEPS_PER_MESSAGE
                || client_id.to_string().len() > MAX_CLIENT_ID_CHARS
            {
                return Flow::Continue;
            }
            if !has_access(&state.db, who.user_id, note).await {
                return gone(state, note, conn);
            }
            let accepted = {
                let mut rooms = state.live.rooms();
                let Some(room) = rooms.get_mut(&note) else {
                    return Flow::Close;
                };
                // La suite d'un départ refusé : elle s'appuie sur son début.
                let peer = room.peers.get_mut(&conn);
                if let Some(depart) = peer.and_then(|p| p.depart.as_mut())
                    && depart.more
                {
                    depart.extend(steps, more);
                    return Flow::Continue;
                }
                // Un envoi refait (réponse lente, page qu'on quitte) reprend les
                // étapes déjà reçues de cette page : elles ne comptent qu'une fois.
                let known = room.client_ids.get(version..).filter(|ids| {
                    ids.len() <= steps.len() && ids.iter().all(|id| *id == client_id)
                });
                let Some(known) = known.map(<[Value]>::len) else {
                    // Version dépassée : la page recevra les étapes qui lui
                    // manquent, recalera les siennes et les renverra. Si elle
                    // s'en va, une autre le fera (`leave`).
                    if (more || doc.is_some()) && version <= room.version() {
                        let mut depart = Depart {
                            user_id: who.user_id,
                            version,
                            client_id,
                            steps: Vec::new(),
                            size: 0,
                            more,
                        };
                        depart.extend(steps, more);
                        if let Some(peer) = room.peers.get_mut(&conn) {
                            peer.depart = Some(depart);
                        }
                    }
                    return Flow::Continue;
                };
                if let Some(peer) = room.peers.get_mut(&conn) {
                    peer.depart = None;
                }
                let steps = &steps[known..];
                if steps.is_empty() {
                    room.version()
                } else if room.steps.len() + steps.len() > MAX_STEPS {
                    let epoch = room.epoch.clone();
                    drop(rooms);
                    state
                        .live
                        .close_room(note, &epoch, &json!({ "type": "reset" }));
                    return Flow::Continue;
                } else {
                    room.append(steps, &client_id)
                }
            };
            match doc {
                Some(doc) => {
                    let title = title.unwrap_or_default();
                    save(state, note, conn, who, accepted, doc, title).await
                }
                None => Flow::Continue,
            }
        }
        Incoming::Cursor { cursor } => {
            if !cursor.is_object() || cursor.to_string().len() > MAX_CURSOR_CHARS {
                return Flow::Continue;
            }
            let mut rooms = state.live.rooms();
            if let Some(room) = rooms.get_mut(&note) {
                if let Some(peer) = room.peers.get_mut(&conn) {
                    peer.cursor = Some(cursor.clone());
                }
                room.send_others(
                    conn,
                    &json!({ "type": "cursor", "peer": conn, "cursor": cursor }),
                );
            }
            Flow::Continue
        }
        Incoming::Title { title } => {
            if !has_access(&state.db, who.user_id, note).await {
                return gone(state, note, conn);
            }
            let title: String = title.trim().chars().take(TITLE_MAX_CHARS).collect();
            let mut rooms = state.live.rooms();
            if let Some(room) = rooms.get_mut(&note) {
                room.title = title.clone();
                room.send_others(conn, &json!({ "type": "title", "title": title }));
            }
            Flow::Continue
        }
        Incoming::Save {
            version,
            doc,
            title,
        } => save(state, note, conn, who, version, doc, title).await,
    }
}

/// La page `conn` a recalé les derniers mots `id` d'une page partie. Ils
/// s'ajoutent sous l'identifiant de leur auteur : s'il revient, il les reconnaît.
/// Aucune étape : plus rien à ajouter (déjà là, ou plus de place dans le texte).
#[allow(clippy::too_many_arguments)]
async fn relayed(
    state: &AppState,
    note: i64,
    conn: u64,
    who: &Who,
    id: u64,
    version: usize,
    steps: Vec<Value>,
    end: Option<(String, String)>,
) -> Flow {
    if !has_access(&state.db, who.user_id, note).await {
        return gone(state, note, conn);
    }
    let author = {
        let rooms = state.live.rooms();
        rooms
            .get(&note)
            .and_then(|r| r.departs.get(&id))
            .map(|d| d.user_id)
    };
    let allowed = match author {
        Some(user) => has_access(&state.db, user, note).await,
        None => false,
    };
    let accepted = {
        let mut rooms = state.live.rooms();
        let Some(room) = rooms.get_mut(&note) else {
            return Flow::Close;
        };
        // Retirés dès la première réponse valable : jamais ajoutés deux fois.
        // Une réponse faite sur une version dépassée est à refaire.
        let ready = !allowed || steps.is_empty() || version == room.version();
        let depart = if ready {
            room.departs.remove(&id)
        } else {
            None
        };
        let accepted = depart
            .filter(|_| allowed && !steps.is_empty())
            .map(|d| room.append(&steps, &d.client_id));
        room.offer(conn);
        accepted
    };
    match (accepted, end) {
        (Some(version), Some((doc, title))) => {
            save(state, note, conn, who, version, doc, title).await
        }
        _ => Flow::Continue,
    }
}

/// Plus d'accès à la note : la page est prévenue et le canal se ferme.
fn gone(state: &AppState, note: i64, conn: u64) -> Flow {
    let rooms = state.live.rooms();
    if let Some(peer) = rooms.get(&note).and_then(|r| r.peers.get(&conn)) {
        let _ = peer
            .tx
            .send(Utf8Bytes::from(json!({ "type": "gone" }).to_string()));
    }
    Flow::Close
}

/// Enregistre le Markdown de la note à la version `version`, si c'est
/// toujours la dernière. Tout le monde reçoit « saved ».
async fn save(
    state: &AppState,
    note: i64,
    conn: u64,
    who: &Who,
    version: usize,
    doc: String,
    title: String,
) -> Flow {
    let doc = normalize_newlines(&doc);
    let title: String = title.trim().chars().take(TITLE_MAX_CHARS).collect();

    let (save_lock, epoch) = {
        let rooms = state.live.rooms();
        let Some(room) = rooms.get(&note) else {
            return Flow::Close;
        };
        (Arc::clone(&room.save_lock), room.epoch.clone())
    };
    // Un enregistrement à la fois par note, jusqu'à l'écriture en base.
    let _saving = save_lock.lock().await;

    let expected = {
        let rooms = state.live.rooms();
        let Some(room) = rooms.get(&note).filter(|r| r.epoch == epoch) else {
            return Flow::Close;
        };
        if version != room.version() {
            // Une version plus récente existe : son auteur l'enregistrera.
            return Flow::Continue;
        }
        if doc == room.saved_md && title == room.saved_title {
            // Rien à écrire (un mot tapé puis effacé), mais l'éditeur attend sa
            // réponse : sans elle, il reste sur « Enregistrement… ».
            room.send_all(&json!({
                "type": "saved",
                "version": version,
                "revision": room.revision,
                "title": title,
                "at": time::hm(time::now()),
            }));
            return Flow::Continue;
        }
        room.revision
    };

    let now = time::now();
    let written = async {
        let mut tx = state.db.begin().await?;
        let revision = sqlx::query_scalar!(
            r#"UPDATE notes SET updated_at = ?, revision = revision + 1
               WHERE id = ? AND revision = ?
                 AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)
               RETURNING revision AS "revision!: i64""#,
            now,
            note,
            expected,
            who.user_id
        )
        .fetch_optional(&mut *tx)
        .await?;
        if revision.is_some() {
            super::cle::ecrire(&mut tx, note, &title, &doc).await?;
            tx.commit().await?;
        }
        Ok::<_, sqlx::Error>(revision)
    }
    .await;

    match written {
        Ok(Some(revision)) => {
            let mut rooms = state.live.rooms();
            if let Some(room) = rooms.get_mut(&note).filter(|r| r.epoch == epoch) {
                room.revision = revision;
                room.saved_md = doc;
                room.saved_title.clone_from(&title);
                room.send_all(&json!({
                    "type": "saved",
                    "version": version,
                    "revision": revision,
                    "title": title,
                    "at": time::hm(now),
                }));
            }
            Flow::Continue
        }
        Ok(None) => {
            if has_access(&state.db, who.user_id, note).await {
                // La note a changé hors de la session (API, Hermès, éditeur
                // sans connexion en direct) : rien n'est écrasé.
                state
                    .live
                    .close_room(note, &epoch, &json!({ "type": "conflict" }));
                Flow::Continue
            } else {
                // Lui seul n'y a plus accès : les autres continuent.
                gone(state, note, conn)
            }
        }
        Err(error) => {
            tracing::error!(%error, "enregistrement en direct");
            Flow::Continue
        }
    }
}

/// Identifiant aléatoire d'une session (16 caractères hexadécimaux).
fn epoch() -> String {
    let bytes: [u8; 8] = rand::random();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(
                header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                value.parse().unwrap(),
            );
        }
        map
    }

    #[test]
    fn les_mots_en_attente_ne_prennent_pas_toute_la_memoire() {
        let room = |steps: usize, departs: u64| {
            let mut room = Room::new(&Loaded {
                title: String::new(),
                body_md: String::new(),
                revision: 0,
            });
            let step = json!({ "stepType": "replace", "from": 1, "to": 1,
                               "slice": { "content": [{ "type": "text", "text": "a" }] } });
            room.append(&vec![step.clone(); steps], &json!("a"));
            for id in 0..departs {
                let mut depart = Depart {
                    user_id: 1,
                    version: 0,
                    client_id: json!("b"),
                    steps: Vec::new(),
                    size: 0,
                    more: false,
                };
                depart.extend(vec![step.clone()], false);
                room.departs.insert(id, depart);
            }
            room
        };
        let mut rooms = HashMap::from([(1, room(1000, 1)), (2, room(1000, 0))]);
        assert_eq!(grace_for(&rooms, 1), GRACE_DEPARTS);
        assert_eq!(grace_for(&rooms, 2), GRACE);
        // Une longue séance d'écriture prend trop de place, seule ou avec d'autres.
        rooms.insert(3, room(20_000, 1));
        assert_eq!(grace_for(&rooms, 3), GRACE);
        rooms.remove(&3);
        assert_eq!(grace_for(&rooms, 1), GRACE_DEPARTS);
    }

    #[test]
    fn origine_de_dashu_seulement() {
        let base = "https://app.dashu.dev";
        assert!(same_origin(
            &headers(&[
                ("origin", "https://app.dashu.dev"),
                ("host", "app.dashu.dev")
            ]),
            base
        ));
        // Tailscale : l'hôte de la requête.
        assert!(same_origin(
            &headers(&[
                ("origin", "https://dashu.example.ts.net"),
                ("host", "dashu.example.ts.net")
            ]),
            base
        ));
        // Proxy qui réécrit Host mais transmet l'hôte d'origine.
        assert!(same_origin(
            &headers(&[
                ("origin", "https://dashu.example.ts.net"),
                ("host", "127.0.0.1:3000"),
                ("x-forwarded-host", "dashu.example.ts.net")
            ]),
            base
        ));
        assert!(same_origin(
            &headers(&[
                ("origin", "http://localhost:3000"),
                ("host", "localhost:3000")
            ]),
            "http://localhost:3000"
        ));
        // La page d'accueil (même site, autre origine), un autre site, rien.
        assert!(!same_origin(
            &headers(&[("origin", "https://dashu.dev"), ("host", "app.dashu.dev")]),
            base
        ));
        assert!(!same_origin(
            &headers(&[
                ("origin", "https://evil.example"),
                ("host", "app.dashu.dev")
            ]),
            base
        ));
        assert!(!same_origin(&headers(&[("host", "app.dashu.dev")]), base));
        assert!(!same_origin(
            &headers(&[("origin", "null"), ("host", "app.dashu.dev")]),
            base
        ));
    }
}
