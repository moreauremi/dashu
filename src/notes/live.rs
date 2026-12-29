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
//! version confirmée, et on l'enregistre si cette version est plus récente que
//! la dernière enregistrée (d'autres peuvent écrire entre-temps : la suite part
//! avec l'enregistrement suivant), avec le même garde-fou de version (`notes.revision`) que
//! l'enregistrement classique.
//!
//! Une page qui se ferme envoie ses derniers mots sans attendre de réponse. Si
//! quelqu'un écrivait au même moment, ils arrivent sur une version dépassée et
//! leur auteur n'est plus là pour les recaler : la session les garde (`Depart`)
//! et les confie à une page encore ouverte, qui les recale à sa place.
//!
//! Claude ou l'API écrivent en base, pas en étapes : la session l'apprend
//! ([`Live::rattraper`]) et garde leur texte (`Ailleurs`). Une page ouverte le met
//! en place chez tout le monde, sur la dernière version : le temps de sa réponse,
//! les étapes des autres attendent chez leurs auteurs. Tant qu'aucune ne l'a fait,
//! chaque enregistrement des pages est réuni avec lui (`fusion`), et rien ne se perd.
//!
//! Les étapes s'accumulent : passé [`PHOTO`], une page présente envoie son
//! document à une version confirmée (une « photo »). Les étapes d'avant
//! l'avant-dernière photo quittent la mémoire, sans déranger personne.
//!
//! Une session vit tant que quelqu'un a la note ouverte, plus une minute de
//! grâce (une reconnexion la retrouve). Rien n'est écrit sur le disque en
//! dehors du Markdown.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::Response;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower_sessions::session::Id;

use super::fusion::{distance, fusion, reprend};
use super::{TITLE_MAX_CHARS, normalize_newlines};
use crate::AppState;
use crate::appli::editeur::{Cible, canal_ouvert};
use crate::auth::session::{self, Ctx};
use crate::tableaux::live::{File, partir};
use crate::time;
use crate::verrou::{self, Element};
use crate::web::{AppError, AppResult};

/// Taille maximale d'un message reçu (le Markdown d'une longue note y tient).
const MAX_MESSAGE: usize = 1 << 20;
/// Étapes au plus par envoi.
const MAX_STEPS_PER_MESSAGE: usize = 1000;
/// Pages au plus sur une même note : une classe.
const MAX_PEERS: usize = 40;
/// Pages au plus d'un même compte sur une même note : ses onglets, son
/// téléphone, et celles qu'une coupure laisse comptées une minute au plus.
const MAX_PEERS_PER_USER: usize = 10;
/// Mémoire des étapes reçues entre deux photos du document.
const PHOTO: usize = 1024 * 1024;
/// Une page n'a pas répondu : une autre est sollicitée après autant d'étapes.
const PHOTO_RELANCE: usize = 64 * 1024;
/// Mémoire d'une note ouverte, au plus : deux textes, deux photos et leurs
/// étapes y tiennent. Au-delà (aucune page n'envoie de photo), la session
/// repart de la version enregistrée.
const MAX_ROOM: usize = 8 * 1024 * 1024;
/// Mémoire de toutes les notes ouvertes, `MAX_HELD` compris (le service a
/// 512 Mo). Au-delà, la plus lourde repart de sa version enregistrée.
const MAX_OPEN: usize = 48 * 1024 * 1024;
/// Messages en attente au plus vers une page ; au-delà elle est coupée, et
/// rattrape ce qui lui manque en revenant.
const FILE: usize = 256;
/// Durée de vie d'une session après le départ de la dernière personne.
const GRACE: Duration = Duration::from_secs(60);
/// La même, quand des mots d'une page partie attendent encore quelqu'un pour les
/// recaler : la prochaine ouverture de la note les retrouve.
const GRACE_DEPARTS: Duration = Duration::from_secs(24 * 3600);
/// Mémoire que ces sessions sans personne prennent au plus, toutes réunies (le
/// service a 512 Mo). Au-delà, la dernière quittée ne reste qu'une minute.
const MAX_HELD: usize = 32 * 1024 * 1024;
/// Taille gardée des dernières étapes d'une page : recalées, elles doivent
/// tenir dans un message.
const MAX_DEPART: usize = MAX_MESSAGE / 2;
/// Avant de confier de nouveau des mots recalés sur une version dépassée.
const RELAY_PAUSE: Duration = Duration::from_secs(1);
/// Le temps laissé à une page pour mettre en place un texte écrit ailleurs. Les
/// étapes reçues entre-temps sont à renvoyer par leurs auteurs.
const POSE: Duration = Duration::from_millis(500);
/// Pages essayées l'une après l'autre avant de répondre à Claude ou à l'API.
const POSE_ESSAIS: usize = 3;
/// Avant de redemander à une page qui donne signe de vie : la frappe passe.
const POSE_PAUSE: Duration = Duration::from_secs(2);
/// Le nom de celui qui écrit par le connecteur reste affiché après son texte.
const VISITE: Duration = Duration::from_secs(4);
/// Mémoire des notes lues par l'API et le connecteur ([`Live::lue`]).
const MAX_LUES: usize = 8 * 1024 * 1024;
/// Passé ce temps, une lecture ne compte plus s'il y en a une plus récente.
const LUE_RECENTE: Duration = Duration::from_secs(600);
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
    neuves: Mutex<HashMap<i64, Neuve>>,
    lues: Mutex<VecDeque<Lue>>,
}

/// Une note telle que l'API ou le connecteur l'a donnée à un compte : ce qu'il en
/// renvoie se compare à elle, pas à ce que d'autres y ont écrit depuis.
struct Lue {
    suivi: Suivi,
    /// `notes.revision` de cette lecture ; sans objet pour les autres.
    revision: i64,
    titre: String,
    texte: String,
    /// Pas une lecture : il vient d'écrire ce titre et ce texte à la place.
    apres: Option<(String, String)>,
    quand: Instant,
    /// Pas une lecture : un texte envoyé, auquel les mots d'autres ont été ajoutés.
    complete: bool,
}

impl Lue {
    fn lecture(&self) -> bool {
        self.apres.is_none() && !self.complete
    }

    fn taille(&self) -> usize {
        let apres = self.apres.as_ref().map_or(0, |(t, x)| t.len() + x.len());
        size_of::<Self>() + self.titre.len() + self.texte.len() + apres
    }
}

/// Qui suit quelle note par l'API. `creee` distingue une note effacée de celle qui
/// reprend son numéro ; `app`, ce qu'une personne écrit dans l'app iPhone de ce que
/// Claude écrit pour elle.
#[derive(Clone, PartialEq)]
pub(crate) struct Suivi {
    pub(crate) note: i64,
    pub(crate) creee: String,
    pub(crate) user: i64,
    pub(crate) app: bool,
}

/// Ce dont un texte envoyé est parti ([`Live::partie_de`]).
pub(crate) struct Partie {
    pub(crate) titre_lu: String,
    /// Le titre et le texte lus, avec ce que le même compte a écrit depuis : ce qui
    /// les sépare de la note vient d'autres personnes.
    pub(crate) titre: String,
    pub(crate) texte: String,
}

/// Un texte écrit hors de la session, que les pages n'ont pas encore.
struct Ailleurs {
    /// Change avec `texte` et avec la version enregistrée : une réponse faite sur
    /// un texte dépassé est ignorée.
    id: u64,
    /// `notes.revision` avant lui : la seule que les pages peuvent annoncer.
    avant: i64,
    /// Ce qui est en base : `saved_md`, et ce qui a été écrit ailleurs.
    texte: String,
    /// Les étapes qui le mettent en place, si la page les envoie en plusieurs fois.
    steps: Vec<String>,
}

/// Une note que « Note rapide » vient de donner. Fermée vide, elle s'efface sans
/// corbeille : seulement si `sure`, donc jamais écrite et vue par une seule page,
/// celle de sa création. Tout est en mémoire : un redémarrage, une journée ou un
/// doute quelconque la gardent.
struct Neuve {
    user: i64,
    /// Distingue une note effacée de celle qui reprend son numéro.
    created_at: i64,
    ouverte: bool,
    sure: bool,
}

/// Au-delà, une note neuve jamais fermée est oubliée ici (et gardée en base).
const NEUVE_SECONDES: i64 = 24 * 3600;

/// La session d'une note.
struct Room {
    /// Identifie cette session : une page qui se reconnecte sait si elle
    /// retrouve la même (et peut renvoyer ce qui n'était pas parti).
    epoch: String,
    /// Sa première connexion : une page d'une session d'avant n'y écrit rien.
    premiere: u64,
    /// Le Markdown de la note à l'ouverture de la session : la version 0.
    /// Vide dès que `photo` le remplace.
    base_md: String,
    /// La version d'où partent `steps`, et le document (JSON de ProseMirror) à
    /// cette version si ce n'est pas 0.
    base: usize,
    photo: String,
    /// La photo suivante. Elle ne sert de départ qu'à l'arrivée d'une autre :
    /// une page en retard trouve encore les étapes qui lui manquent.
    next_photo: Option<(usize, String)>,
    /// La page à qui une photo est demandée.
    asked: Option<u64>,
    /// Mémoire des étapes reçues depuis `next_photo`, et à partir de combien
    /// demander la prochaine.
    fresh: usize,
    ask_at: usize,
    /// Étapes depuis `base`, au format JSON de ProseMirror.
    steps: Vec<String>,
    /// Identifiant de la page qui a envoyé chaque étape.
    client_ids: Vec<Value>,
    /// Mémoire de `steps` et `client_ids`.
    steps_weight: usize,
    title: String,
    /// `notes.revision` après le dernier enregistrement de la session.
    revision: i64,
    /// Création de la note en base ([`Loaded::created_at`]).
    created_at: i64,
    /// La dernière version enregistrée, et son texte. C'est ce qui est en base,
    /// sauf si `ailleurs` y a ajouté quelque chose.
    saved_version: usize,
    saved_md: String,
    saved_title: String,
    ailleurs: Option<Ailleurs>,
    /// Les étapes attendent jusque-là : une page met `ailleurs` en place.
    pose: Option<Instant>,
    /// `ailleurs` est en place.
    posee: Arc<tokio::sync::Notify>,
    /// Les titres remplacés ailleurs : une page qui en renvoie un sans que personne
    /// l'ait tapé n'a pas encore vu le nouveau.
    titres_avant: Vec<String>,
    /// Qui vient d'écrire par le connecteur, et où ; le nombre distingue sa visite
    /// de la suivante.
    visite: Option<(u64, String, Option<Value>)>,
    peers: HashMap<u64, Peer>,
    /// Derniers mots de pages parties, à recaler, par ancienne connexion.
    departs: BTreeMap<u64, Depart>,
    /// Comptes sortis de la session (plus d'accès, ou lecture seule) : un envoi
    /// contrôlé juste avant leur sortie ne s'ajoute plus.
    sortis: HashSet<i64>,
    /// La dernière page à qui ils ont été confiés.
    offered_to: u64,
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
            premiere: 0,
            base_md: note.body_md.clone(),
            base: 0,
            photo: String::new(),
            next_photo: None,
            asked: None,
            fresh: 0,
            ask_at: PHOTO,
            steps: Vec::new(),
            client_ids: Vec::new(),
            steps_weight: 0,
            title: note.title.clone(),
            revision: note.revision,
            created_at: note.created_at,
            saved_version: 0,
            saved_md: note.body_md.clone(),
            saved_title: note.title.clone(),
            ailleurs: None,
            pose: None,
            posee: Arc::default(),
            titres_avant: Vec::new(),
            visite: None,
            peers: HashMap::new(),
            departs: BTreeMap::new(),
            sortis: HashSet::new(),
            offered_to: 0,
            generation: 0,
            save_lock: Arc::default(),
        }
    }

    fn version(&self) -> usize {
        self.base + self.steps.len()
    }

    /// Les auteurs des étapes depuis `version` ; `None` : elle n'existe pas
    /// encore, ou n'est plus en mémoire.
    fn authors_since(&self, version: usize) -> Option<&[Value]> {
        self.client_ids.get(version.checked_sub(self.base)?..)
    }

    /// Personne, mais des mots en attente, ou des étapes que leur auteur, parti
    /// d'un coup, n'a pas enregistrées : la prochaine page le fera.
    fn waiting(&self) -> bool {
        self.peers.is_empty() && (!self.departs.is_empty() || self.saved_version < self.version())
    }

    /// La mémoire qu'elle prend, à peu près.
    fn weight(&self) -> usize {
        let leaving = self.peers.values().filter_map(|p| p.depart.as_ref());
        let departs = self.departs.values().chain(leaving);
        self.base_md.len()
            + self.saved_md.len()
            + self.photo.len()
            + self.next_photo.as_ref().map_or(0, |(_, doc)| doc.len())
            + self.steps_weight
            + self.ailleurs.as_ref().map_or(0, |a| {
                a.texte.len() + a.steps.iter().map(|step| step_weight(step)).sum::<usize>()
            })
            + departs
                .flat_map(|d| &d.steps)
                .map(|step| step_weight(step))
                .sum::<usize>()
    }

    /// La même, avec les messages en attente. Les pages d'une note partagent
    /// les mêmes : la file la plus longue compte.
    fn weight_with_queue(&self) -> usize {
        let queues = self.peers.values().map(|p| p.file.en_attente());
        self.weight() + queues.max().unwrap_or(0)
    }

    /// Trop d'étapes depuis la dernière photo : en demande une, à une page
    /// différente à chaque fois.
    fn ask_photo(&mut self) {
        if self.fresh < self.ask_at {
            return;
        }
        let mut able: Vec<u64> = self
            .peers
            .iter()
            .filter(|(_, p)| p.photos)
            .map(|(id, _)| *id)
            .collect();
        able.sort_unstable();
        if able.is_empty() {
            return;
        }
        let conn = able[self.version() % able.len()];
        self.ask_at = self.fresh + PHOTO_RELANCE;
        self.asked = Some(conn);
        if let Some(peer) = self.peers.get(&conn) {
            peer.file.envoyer(r#"{"type":"photo"}"#.into());
        }
    }

    /// Range la photo de la page `conn`, si elle lui était demandée. Les
    /// étapes d'avant la précédente ne servent plus, sauf à des mots en attente.
    fn take_photo(&mut self, conn: u64, version: usize, doc: String) {
        let from = self.next_photo.as_ref().map_or(self.base, |(v, _)| *v);
        if self.asked != Some(conn) || version <= from || version > self.version() {
            return;
        }
        let leaving = self.peers.values().filter_map(|p| p.depart.as_ref());
        if self
            .departs
            .values()
            .chain(leaving)
            .any(|d| d.version < from)
        {
            return;
        }
        self.asked = None;
        if let Some((base, photo)) = self.next_photo.replace((version, doc)) {
            self.steps.drain(..base - self.base);
            self.client_ids.drain(..base - self.base);
            self.base = base;
            self.photo = photo;
            self.base_md = String::new();
            self.steps_weight = steps_weight(&self.steps, &self.client_ids);
        }
        let after = version - self.base;
        self.fresh = steps_weight(&self.steps[after..], &self.client_ids[after..]);
        self.ask_at = PHOTO;
    }

    /// Les champs dont une page part pour refaire le document.
    fn start_json(&self) -> String {
        format!(
            r#""base":{},"photo":{},"doc":{},"steps":[{}],"clientIDs":{}"#,
            self.base,
            Value::from(self.photo.as_str()),
            Value::from(self.base_md.as_str()),
            self.steps.join(","),
            json!(self.client_ids),
        )
    }

    /// Ce que dit la base : `saved_md`, et ce qui a été écrit ailleurs.
    fn en_base(&self) -> &str {
        self.ailleurs.as_ref().map_or(&self.saved_md, |a| &a.texte)
    }

    /// La `notes.revision` à annoncer aux pages. Celle d'avant `ailleurs` tant
    /// qu'elles ne l'ont pas : repliées sur l'enregistrement classique, elles ne
    /// l'écrasent pas.
    fn revision_vue(&self) -> i64 {
        self.ailleurs.as_ref().map_or(self.revision, |a| a.avant)
    }

    /// Une page met en place un texte écrit ailleurs : les étapes attendent.
    fn en_pose(&self) -> bool {
        self.pose.is_some_and(|fin| Instant::now() < fin)
    }

    /// La note a changé en base hors de la session.
    fn recevoir(&mut self, id: u64, note: Loaded) {
        let avant = self.revision_vue();
        self.revision = note.revision;
        if note.title != self.saved_title {
            // Un titre qu'on est en train de taper ici passe devant.
            if self.title == self.saved_title {
                let titre = std::mem::replace(&mut self.title, note.title.clone());
                self.titres_avant.push(titre);
                self.send_all(&json!({ "type": "title", "title": note.title, "ailleurs": true }));
            }
            self.saved_title = note.title;
        }
        self.ailleurs = (note.body_md != self.saved_md).then_some(Ailleurs {
            id,
            avant,
            texte: note.body_md,
            steps: Vec::new(),
        });
    }

    /// Confie le texte écrit ailleurs à la page `conn`, sinon à celle qui a donné
    /// signe de vie en dernier parmi les moins sollicitées. Les étapes des autres
    /// attendent sa réponse : elle porte alors sur la dernière version. Faux : aucune
    /// page ne sait le faire.
    fn confier(&mut self, conn: Option<u64>) -> bool {
        let Some(ailleurs) = &self.ailleurs else {
            return false;
        };
        let sait = |id: &u64| self.peers.get(id).is_some_and(|p| p.textes);
        let choix = conn.filter(sait).or_else(|| {
            let sachant = self.peers.iter().filter(|(_, p)| p.textes);
            sachant
                .min_by_key(|(_, p)| (p.demandes, p.vu.elapsed()))
                .map(|(id, _)| *id)
        });
        let Some(peer) = choix.and_then(|id| self.peers.get_mut(&id)) else {
            return false;
        };
        peer.demandes += 1;
        let message = json!({
            "type": "texte",
            "id": ailleurs.id,
            "version": self.saved_version,
            "doc": ailleurs.texte,
        });
        peer.file.envoyer(message.to_string().into());
        self.pose = Some(Instant::now() + POSE);
        true
    }

    /// La page `conn` a mis en place le texte `id`, sur la version `version`. Faux :
    /// ce texte est dépassé, ou la suite de sa réponse arrive.
    fn poser(
        &mut self,
        conn: u64,
        id: u64,
        version: usize,
        steps: Vec<String>,
        more: bool,
    ) -> bool {
        let courante = version == self.version() && version == self.saved_version;
        let Some(ailleurs) = self.ailleurs.as_mut().filter(|a| a.id == id) else {
            return false;
        };
        if !courante {
            ailleurs.steps.clear();
            return false;
        }
        ailleurs.steps.extend(steps);
        if more {
            return false;
        }
        let Some(ailleurs) = self.ailleurs.take() else {
            return false;
        };
        self.pose = None;
        if let Some(peer) = self.peers.get_mut(&conn) {
            peer.demandes = 0;
        }
        // Même vides, elles disent aux pages de renvoyer ce qui attendait.
        self.append(ailleurs.steps, &json!(format!("ailleurs-{id}")));
        self.saved_version = self.version();
        self.saved_md = ailleurs.texte;
        self.posee.notify_one();
        true
    }

    /// Ce qui est enregistré, dit à toutes les pages.
    fn dire_enregistre(&mut self, at: i64) {
        self.send_all(&json!({
            "type": "saved",
            "version": self.saved_version,
            "revision": self.revision_vue(),
            "title": self.saved_title,
            "at": time::hm(at),
        }));
    }

    /// Les présents, tels que les pages les affichent, et celui qui écrit par le
    /// connecteur.
    fn peers_json(&self) -> Value {
        let mut peers: Vec<_> = self.peers.iter().collect();
        peers.sort_by_key(|(id, _)| **id);
        let visite = self.visite.iter().map(|(_, nom, cursor)| {
            json!({
                "id": 0,
                "name": nom,
                "initials": nom.chars().next().map(String::from),
                "color": "orange",
                "cursor": cursor,
            })
        });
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
                .chain(visite)
                .collect(),
        )
    }

    /// Envoie à toutes les pages sauf `except`. Une file pleine coupe la page :
    /// sa boucle voit sa file fermée et sort (`Live::leave`).
    fn send(&mut self, except: Option<u64>, message: String) {
        let text = Utf8Bytes::from(message);
        let departs = &mut self.departs;
        self.peers.retain(|id, peer| {
            let sent = Some(*id) == except || peer.file.envoyer(text.clone());
            if !sent && let Some(depart) = peer.depart.take() {
                departs.insert(*id, depart);
            }
            sent
        });
    }

    fn send_all(&mut self, message: &Value) {
        self.send(None, message.to_string());
    }

    fn send_others(&mut self, conn: u64, message: &Value) {
        self.send(Some(conn), message.to_string());
    }

    /// Le curseur de la page `conn`. Elle ne l'envoie que si plus rien n'attend
    /// chez elle : ses derniers mots sont passés, ou n'ont plus de place. Les
    /// garder retiendrait toutes les étapes tant qu'elle reste ouverte.
    fn set_cursor(&mut self, conn: u64, cursor: &Value) {
        if let Some(peer) = self.peers.get_mut(&conn) {
            peer.cursor = Some(cursor.clone());
            if peer.depart.as_ref().is_some_and(|d| !d.more) {
                peer.depart = None;
            }
        }
        self.send_cursor(conn, cursor);
    }

    /// Un curseur se perd sans dommage : il ne prend que la moitié d'une file.
    fn send_cursor(&self, conn: u64, cursor: &Value) {
        let message = json!({ "type": "cursor", "peer": conn, "cursor": cursor });
        let text = Utf8Bytes::from(message.to_string());
        for (id, peer) in &self.peers {
            if *id != conn && peer.file.moitie_libre() {
                peer.file.envoyer(text.clone());
            }
        }
    }

    /// Ajoute des étapes à la suite et les diffuse. Rend la nouvelle version.
    fn append(&mut self, steps: Vec<String>, client_id: &Value) -> usize {
        let from = self.version();
        let ids = vec![client_id.clone(); steps.len()];
        let message = format!(
            r#"{{"type":"steps","from":{from},"steps":[{}],"clientIDs":{}}}"#,
            steps.join(","),
            json!(ids),
        );
        let weight = steps_weight(&steps, &ids);
        self.steps_weight += weight;
        self.fresh += weight;
        self.steps.extend(steps);
        self.client_ids.extend(ids);
        self.send(None, message);
        self.ask_photo();
        self.version()
    }

    /// Confie à la page `conn` les plus anciens mots en attente. Une page qui ne
    /// connaît pas ce message l'ignore : une autre le recevra. Seule la
    /// première réponse compte (`relayed`).
    fn offer(&mut self, conn: u64) {
        if let Some((id, depart)) = self.departs.first_key_value()
            && let Some(peer) = self.peers.get(&conn)
            && (self.base == 0 || peer.photos)
        {
            let message = format!(
                r#"{{"type":"relay","id":{id},{},"version":{},"clientID":{},"last":[{}]}}"#,
                self.start_json(),
                depart.version,
                depart.client_id,
                depart.steps.join(","),
            );
            peer.file.envoyer(message.into());
            self.offered_to = conn;
        }
    }
}

/// Une étape, en mémoire.
fn step_weight(step: &str) -> usize {
    size_of::<String>() + step.len()
}

/// Des étapes et leurs auteurs, en mémoire.
fn steps_weight(steps: &[String], client_ids: &[Value]) -> usize {
    let ids = client_ids
        .iter()
        .map(|id| size_of::<Value>() + id.as_str().map_or(0, str::len));
    steps.iter().map(|step| step_weight(step)).sum::<usize>() + ids.sum::<usize>()
}

fn texts(steps: &[Value]) -> Vec<String> {
    steps.iter().map(Value::to_string).collect()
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
    user_id: i64,
    name: String,
    initials: String,
    color: String,
    file: File,
    /// Elle sait envoyer une photo, et partir d'une photo.
    photos: bool,
    /// Elle sait mettre en place un texte écrit ailleurs.
    textes: bool,
    /// Son dernier message, et combien de textes elle a laissés sans réponse.
    vu: Instant,
    demandes: u32,
    cursor: Option<Value>,
    /// Ce qu'elle a envoyé en partant, si une étape d'un autre l'a devancée.
    depart: Option<Depart>,
}

/// Les dernières étapes d'une page, faites sur la version dépassée `version`.
struct Depart {
    user_id: i64,
    version: usize,
    client_id: Value,
    steps: Vec<String>,
    size: usize,
    /// La suite arrive dans le message suivant.
    more: bool,
}

impl Depart {
    /// Au-delà de `MAX_DEPART`, le début est gardé : il se tient seul.
    fn extend(&mut self, steps: Vec<String>, more: bool) {
        self.more = more;
        self.size += steps.iter().map(String::len).sum::<usize>();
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
    photos: bool,
    textes: bool,
}

/// La note telle qu'elle est en base.
pub(crate) struct Loaded {
    pub(crate) title: String,
    pub(crate) body_md: String,
    pub(crate) revision: i64,
    /// Distingue une note effacée de celle qui reprend son numéro.
    pub(crate) created_at: i64,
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
        /// Les étapes d'une page partie, recalées (réponse au message `relay`), ou
        /// celles qui mettent en place un texte écrit ailleurs (`texte`).
        relay: Option<u64>,
        /// Où finit ce texte : le curseur de celui qui l'a écrit.
        cursor: Option<Value>,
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
    /// Le document (JSON de ProseMirror, en texte) à la version `version`.
    Photo { version: usize, doc: String },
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

    fn neuves(&self) -> MutexGuard<'_, HashMap<i64, Neuve>> {
        self.neuves.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// « Note rapide » a donné la note `note` à `user`. `sure` : elle vient
    /// d'être créée ; une note vierge resservie a pu être ouverte ailleurs.
    pub(super) fn naitre(&self, note: i64, user: i64, created_at: i64, sure: bool) {
        let mut neuves = self.neuves();
        let limite = time::now() - NEUVE_SECONDES;
        neuves.retain(|_, n| n.created_at > limite);
        neuves.insert(
            note,
            Neuve {
                user,
                created_at,
                ouverte: false,
                sure,
            },
        );
    }

    /// La page de la note s'affiche. Vrai pour celle qui suit sa création ; toute
    /// autre (deuxième onglet, autre compte, rechargement) met la note en doute.
    pub(super) fn ouvrir(&self, note: i64, user: i64) -> bool {
        let mut neuves = self.neuves();
        let Some(neuve) = neuves.get_mut(&note) else {
            return false;
        };
        if neuve.user == user && !neuve.ouverte {
            neuve.ouverte = true;
            return true;
        }
        neuve.sure = false;
        false
    }

    /// Quelqu'un a écrit dans la note, ou l'a lue ailleurs que dans sa page : elle
    /// ne s'effacera plus toute seule.
    pub(crate) fn doute(&self, note: i64) {
        if let Some(neuve) = self.neuves().get_mut(&note) {
            neuve.sure = false;
        }
    }

    /// La création de la note, si rien ne dit qu'elle ait servi : ni écriture, ni
    /// autre page. Ne répond qu'une fois.
    pub(super) fn vierge(&self, note: i64, user: i64) -> Option<i64> {
        let neuve = self.neuves().remove(&note)?;
        let seule = self.rooms().get(&note).is_none_or(|room| {
            room.version() == 0
                && room.title.is_empty()
                && room.departs.is_empty()
                && room.peers.len() <= 1
        });
        (neuve.sure && neuve.ouverte && neuve.user == user && seule).then_some(neuve.created_at)
    }

    /// La note est ouverte quelque part, ou des mots n'y sont pas encore enregistrés.
    pub(crate) fn occupee(&self, note: i64) -> bool {
        self.rooms().get(&note).is_some_and(|room| {
            !room.peers.is_empty()
                || !room.departs.is_empty()
                || room.saved_version < room.version()
        })
    }

    /// Entre dans la session de la note (créée au besoin). Renvoie
    /// l'identifiant de la connexion et le message `init`, ou `None` si la
    /// note a déjà trop de monde, ou trop de pages de ce compte, ou part d'une
    /// photo que cette page, chargée avant une mise à jour de dashu, ne saurait
    /// pas lire.
    fn join(&self, note: i64, who: &Who, file: File, loaded: &Loaded) -> Option<(u64, Utf8Bytes)> {
        let mut rooms = self.rooms();
        let autre = |room: &Room| room.peers.values().any(|p| p.user_id != who.user_id);
        if rooms.get(&note).is_some_and(autre) {
            self.doute(note);
        }
        let conn = self.id();
        let neuve = || Room {
            premiere: conn,
            ..Room::new(loaded)
        };
        // Note effacée et son numéro repris par une autre, des pages encore ouvertes :
        // elles n'ont rien à faire dans la nouvelle.
        if let Some(room) = rooms.get_mut(&note)
            && room.created_at < loaded.created_at
        {
            room.send_all(&json!({ "type": "gone" }));
            *room = neuve();
        }
        let room = rooms.entry(note).or_insert_with(neuve);
        // Session vide (délai de grâce), mais note effacée et son numéro repris par
        // une autre, ou revenue à un ancien état : elle repart de la base. Modifiée
        // ailleurs depuis, elle continue (`rattraper`) : une page coupée y revient.
        if room.peers.is_empty()
            && (room.created_at != loaded.created_at
                || room.revision >= loaded.revision && room.en_base() != loaded.body_md)
        {
            *room = neuve();
        }
        let own = room.peers.values().filter(|p| p.user_id == who.user_id);
        if room.peers.len() >= MAX_PEERS
            || own.count() >= MAX_PEERS_PER_USER
            || (room.base > 0 && !who.photos)
        {
            return None;
        }
        room.sortis.remove(&who.user_id);
        room.peers.insert(
            conn,
            Peer {
                user_id: who.user_id,
                name: who.name.clone(),
                initials: who.initials.clone(),
                color: who.color.clone(),
                file,
                photos: who.photos,
                textes: who.textes,
                vu: Instant::now(),
                demandes: 0,
                cursor: None,
                depart: None,
            },
        );
        room.generation += 1;
        let peers = room.peers_json();
        room.send_others(conn, &json!({ "type": "peers", "peers": peers }));
        let init = format!(
            r#"{{"type":"init","epoch":"{}","version":{},"saved":{},{},"title":{},"revision":{},"me":{conn},"peers":{peers}}}"#,
            room.epoch,
            room.version(),
            room.saved_version,
            room.start_json(),
            Value::from(room.title.as_str()),
            room.revision_vue(),
        );
        room.offer(conn);
        if !room.en_pose() {
            room.confier(who.textes.then_some(conn));
        }
        self.trim(&mut rooms, note);
        Some((conn, init.into()))
    }

    /// Tient les plafonds de mémoire, après un ajout à la note `note`. Ce qui
    /// dépasse part de la mémoire ; le Markdown enregistré, lui, reste.
    fn trim(&self, rooms: &mut HashMap<i64, Room>, note: i64) {
        let reset = |room: Option<Room>| {
            if let Some(mut room) = room {
                tracing::warn!("notes en direct : session trop lourde, elle repart");
                room.send_all(&json!({ "type": "reset" }));
            }
        };
        if rooms.get(&note).is_some_and(|r| r.weight() > MAX_ROOM) {
            reset(rooms.remove(&note));
        }
        let mut total: usize = rooms.values().map(Room::weight_with_queue).sum();
        if total <= MAX_OPEN {
            return;
        }
        // D'abord celles que plus personne ne regarde et qui n'ont rien à dire.
        rooms.retain(|_, r| !r.peers.is_empty() || r.waiting());
        total = rooms.values().map(Room::weight_with_queue).sum();
        while total > MAX_OPEN
            && let Some((weight, heaviest)) = rooms
                .iter()
                .map(|(id, r)| (r.weight_with_queue(), *id))
                .max()
        {
            total -= weight;
            reset(rooms.remove(&heaviest));
        }
    }

    /// Quitte la session. La dernière personne partie, la session reste une
    /// minute, le temps d'une reconnexion.
    fn leave(self: &Arc<Self>, note: i64, conn: u64) {
        let mut rooms = self.rooms();
        let Some(room) = rooms.get_mut(&note) else {
            return;
        };
        // Déjà retirée si sa file était pleine.
        if let Some(depart) = room.peers.remove(&conn).and_then(|p| p.depart) {
            room.departs.insert(conn, depart);
            if room.departs.len() > MAX_PEERS {
                room.departs.pop_first();
            }
        }
        room.generation += 1;
        if !room.peers.is_empty() {
            let peers = room.peers_json();
            room.send_all(&json!({ "type": "peers", "peers": peers }));
            if let Some(last) = room.peers.keys().max().copied() {
                room.offer(last);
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
        if let Some(room) = self.rooms().get_mut(&note) {
            room.offer(conn);
        }
    }

    /// La page `conn` donne signe de vie : un texte écrit ailleurs qui attend
    /// toujours lui est confié.
    fn signe_de_vie(&self, note: i64, conn: u64) {
        if let Some(room) = self.rooms().get_mut(&note)
            && let Some(peer) = room.peers.get_mut(&conn)
        {
            peer.vu = Instant::now();
            if peer.textes && room.pose.is_none_or(|fin| fin.elapsed() > POSE_PAUSE) {
                room.confier(Some(conn));
            }
        }
    }

    fn id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn lues(&self) -> MutexGuard<'_, VecDeque<Lue>> {
        self.lues.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn retenir(&self, lue: Lue) {
        let mut lues = self.lues();
        lues.push_back(lue);
        let mut total: usize = lues.iter().map(Lue::taille).sum();
        // Les plus anciennes d'abord : une lecture ne survit jamais aux écritures qui la suivent.
        while total > MAX_LUES
            && let Some(lue) = lues.pop_front()
        {
            total -= lue.taille();
        }
    }

    /// L'API ou le connecteur vient de donner ce texte de la note à `suivi` ; ou,
    /// `complete`, il vient de l'envoyer et n'a pas été écrit tel quel.
    pub(crate) fn lue(
        &self,
        suivi: Suivi,
        revision: i64,
        titre: &str,
        texte: &str,
        complete: bool,
    ) {
        self.lues()
            .retain(|l| l.suivi != suivi || l.apres.is_some() || l.texte != texte);
        self.retenir(Lue {
            suivi,
            revision,
            titre: titre.to_string(),
            texte: texte.to_string(),
            apres: None,
            quand: Instant::now(),
            complete,
        });
    }

    /// `suivi` écrit la note, de `avant` à `apres` (titre, texte). À dire sous le
    /// verrou d'écriture de la base : les écritures se suivent ici dans le même ordre.
    pub(crate) fn ecrite(&self, suivi: Suivi, avant: (&str, &str), apres: (&str, &str)) {
        // Rien lu avant : rien à comparer plus tard.
        if !self.lues().iter().any(|l| l.suivi == suivi) {
            return;
        }
        self.retenir(Lue {
            suivi,
            revision: 0,
            titre: avant.0.to_string(),
            texte: avant.1.to_string(),
            apres: Some((apres.0.to_string(), apres.1.to_string())),
            quand: Instant::now(),
            complete: false,
        });
    }

    /// L'écriture que [`Live::ecrite`] vient de noter n'a pas abouti.
    pub(crate) fn annulee(&self, suivi: &Suivi, apres: (&str, &str)) {
        let mut lues = self.lues();
        let elle = lues.iter().rposition(|l| {
            let ecrit = l.apres.as_ref().map(|(t, x)| (t.as_str(), x.as_str()));
            l.suivi == *suivi && ecrit == Some(apres)
        });
        if let Some(i) = elle {
            lues.remove(i);
        }
    }

    /// Ce dont `suivi` est parti pour écrire `envoi` : de ce qu'il a lu de la note,
    /// le plus proche. Deux conversations de Claude peuvent l'avoir lue à deux
    /// moments. S'il renvoie un texte déjà complété par les mots d'autres, il les a
    /// vus et n'en veut pas : c'est sa dernière lecture. S'il dit laquelle (`revision`),
    /// c'est elle, ou rien si elle est oubliée.
    pub(crate) fn partie_de(
        &self,
        suivi: &Suivi,
        envoi: &str,
        revision: Option<i64>,
    ) -> Option<Partie> {
        let lues = self.lues();
        let siennes: Vec<&Lue> = lues.iter().filter(|l| l.suivi == *suivi).collect();
        let derniere = siennes.iter().rposition(|l| l.lecture())?;
        let insiste = siennes.iter().any(|l| l.complete && l.texte == envoi);
        // Renvoyer une ancienne lecture telle quelle, c'est vouloir y revenir ; et un
        // texte tout neuf ne part d'aucune en particulier.
        let avant = (0..derniere).rev().filter(|&i| {
            let l = siennes[i];
            !insiste
                && l.lecture()
                && l.texte != envoi
                && l.quand.elapsed() < LUE_RECENTE
                && reprend(&l.texte, envoi)
        });
        let choisie = match revision {
            Some(r) => siennes
                .iter()
                .rposition(|l| l.lecture() && l.revision == r)?,
            None => std::iter::once(derniere)
                .chain(avant)
                .min_by_key(|&i| distance(&siennes[i].texte, envoi))?,
        };
        let lue = siennes[choisie];
        let (mut titre, mut texte) = (lue.titre.clone(), lue.texte.clone());
        // Ce qu'il a écrit lui-même depuis, `envoi` le remplace : la lecture en tient
        // compte, et il ne lui manque que ce que d'autres ont changé.
        for ecrite in &siennes[choisie + 1..] {
            let Some((apres_titre, apres_texte)) = &ecrite.apres else {
                continue;
            };
            if titre == ecrite.titre || ecrite.titre != *apres_titre {
                titre.clone_from(apres_titre);
            }
            texte = fusion(&ecrite.texte, apres_texte, &texte);
        }
        Some(Partie {
            titre_lu: lue.titre.clone(),
            titre,
            texte,
        })
    }

    /// La note vient de changer en base hors de sa session (Claude, l'API) : si elle
    /// est ouverte, ses pages reçoivent le texte, le titre et les étiquettes, et on
    /// attend qu'il soit en place, un court instant. `nom` : qui écrit, à montrer.
    pub(crate) async fn ecrite_ailleurs(
        self: &Arc<Self>,
        db: &SqlitePool,
        user: i64,
        note: i64,
        nom: Option<&str>,
    ) {
        self.doute(note);
        // Qui vient de perdre l'accès ne reçoit pas ce texte.
        self.lecture_seule(db, note).await;
        self.rattraper(db, user, note).await;
        let visite = self.id();
        if let Some(room) = self.rooms().get_mut(&note) {
            room.send_all(&json!({ "type": "tags" }));
            if let Some(nom) = nom.filter(|_| room.ailleurs.is_some()) {
                room.visite = Some((visite, nom.to_string(), None));
                let peers = room.peers_json();
                room.send_all(&json!({ "type": "peers", "peers": peers }));
                self.fin_de_visite(note, visite);
            }
        }
        for _ in 0..POSE_ESSAIS {
            let posee = {
                let mut rooms = self.rooms();
                let Some(room) = rooms.get_mut(&note) else {
                    return;
                };
                if !room.confier(None) {
                    return;
                }
                Arc::clone(&room.posee)
            };
            let _ = tokio::time::timeout(POSE, posee.notified()).await;
        }
        // Personne n'a répondu : le texte est en base, et attend la prochaine page qui
        // donne signe de vie. Celles qui tapent renvoient ce qui attendait.
        if let Some(room) = self.rooms().get_mut(&note)
            && room.ailleurs.is_some()
        {
            room.pose = Some(Instant::now());
            room.append(Vec::new(), &Value::Null);
        }
    }

    /// Retire bientôt le nom de celui qui a écrit par le connecteur.
    fn fin_de_visite(self: &Arc<Self>, note: i64, visite: u64) {
        let live = Arc::clone(self);
        tokio::spawn(async move {
            tokio::time::sleep(VISITE).await;
            if let Some(room) = live.rooms().get_mut(&note)
                && room.visite.as_ref().is_some_and(|(id, ..)| *id == visite)
            {
                room.visite = None;
                let peers = room.peers_json();
                room.send_all(&json!({ "type": "peers", "peers": peers }));
            }
        });
    }

    /// Relit la note en base : ce qu'elle a de plus que la session est à mettre en
    /// place dans les pages.
    async fn rattraper(&self, db: &SqlitePool, user: i64, note: i64) {
        let Some(save_lock) = self.rooms().get(&note).map(|r| Arc::clone(&r.save_lock)) else {
            return;
        };
        let _saving = save_lock.lock().await;
        if let Ok(Some(lue)) = load(db, user, note).await
            && let Some(room) = self.rooms().get_mut(&note)
            && room.created_at == lue.created_at
            && room.revision < lue.revision
        {
            room.recevoir(self.id(), lue);
        }
    }

    /// Les confie de nouveau à `conn` un peu plus tard, sauf si une autre page
    /// les a reçus entre-temps : une seule essaie à la fois.
    fn offer_again(self: &Arc<Self>, note: i64, conn: u64) {
        let live = Arc::clone(self);
        tokio::spawn(async move {
            tokio::time::sleep(RELAY_PAUSE).await;
            if let Some(room) = live.rooms().get_mut(&note)
                && room.offered_to == conn
            {
                room.offer(conn);
            }
        });
    }

    /// Ferme la session pour tout le monde après lui avoir envoyé `message`.
    /// Les connexions se terminent une fois le message lu.
    fn close_room(&self, note: i64, epoch: &str, message: &Value) {
        let mut rooms = self.rooms();
        if rooms.get(&note).is_some_and(|r| r.epoch == epoch)
            && let Some(mut room) = rooms.remove(&note)
        {
            room.send_all(message);
        }
    }

    /// La note vient d'être réécrite devant de nouveaux lecteurs : sa session, qui garde
    /// le texte d'avant, repart de la base. Ses pages se reconnectent.
    pub(crate) fn repartir(&self, note: i64) {
        if let Some(mut room) = self.rooms().remove(&note) {
            room.send_all(&json!({ "type": "reset" }));
        }
    }

    /// Le compte `user` vient de perdre l'accès à un espace (retiré, parti, bloqué) ou d'être suspendu : ses pages ouvertes sur une note qu'il ne
    /// peut plus lire sont prévenues tout de suite (`gone`) et sorties de la session. Sans cela, il garderait la note,
    /// et les mots des autres, jusqu'à son prochain envoi ou au battement de 30 secondes (`run`). Ce qu'il avait envoyé
    /// en partant (`depart`) n'est pas confié à une autre page.
    pub async fn acces_perdu(&self, db: &SqlitePool, user: i64) {
        let notes: Vec<i64> = self
            .rooms()
            .iter()
            .filter(|(_, room)| room.peers.values().any(|p| p.user_id == user))
            .map(|(note, _)| *note)
            .collect();
        for note in notes {
            self.sortir(db, user, note).await;
        }
    }

    /// La note `note` vient de passer en lecture seule : ceux qui l'ont ouverte et ne peuvent plus la modifier sont
    /// prévenus tout de suite (`locked`) et sortis de la session. Ce que la session a déjà reçu d'eux y reste.
    pub(crate) async fn lecture_seule(&self, db: &SqlitePool, note: i64) {
        let presents: HashSet<i64> = self
            .rooms()
            .get(&note)
            .map(|room| room.peers.values().map(|p| p.user_id).collect())
            .unwrap_or_default();
        for user in presents {
            self.sortir(db, user, note).await;
        }
    }

    /// Des notes viennent de changer d'espace, ou un espace de perdre ses membres : ceux qui ne peuvent plus écrire dans
    /// une note ouverte en sortent tout de suite, avant d'en recevoir un mot de plus.
    pub(crate) async fn acces_revus(&self, db: &SqlitePool) {
        for note in self.open_rooms() {
            self.lecture_seule(db, note).await;
        }
    }

    /// Sort de la session les pages du compte, s'il ne peut plus écrire dans la note. Rend alors le message qui leur
    /// dit pourquoi.
    async fn sortir(&self, db: &SqlitePool, user: i64, note: i64) -> Option<Value> {
        let message = refus(db, user, note).await?;
        if let Some(room) = self.rooms().get_mut(&note) {
            room.sortis.insert(user);
            room.peers.retain(|_, peer| {
                let partie = peer.user_id == user;
                if partie {
                    peer.file.envoyer(message.to_string().into());
                }
                !partie
            });
        }
        Some(message)
    }

    /// Numéros des notes ouvertes en direct (page d'administration, tests).
    pub fn open_rooms(&self) -> Vec<i64> {
        self.rooms().keys().copied().collect()
    }
}

/// `?photos=1` : la page sait envoyer et lire une photo du document.
#[derive(Deserialize)]
pub struct Capacites {
    photos: Option<u8>,
    /// `&textes=1` : elle sait mettre en place un texte écrit ailleurs.
    textes: Option<u8>,
}

/// `GET /notes/{id}/live` : ouvre le canal en direct de la note.
pub async fn socket(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(capacites): Query<Capacites>,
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
    load(&state.db, ctx.user.id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    // Passée en lecture seule pendant une coupure : la page qui revient l'apprend
    // par le canal, comme celles qui étaient restées.
    if let Some(message) = refus(&state.db, ctx.user.id, id).await {
        return Ok(ws.on_upgrade(async move |mut socket| {
            let _ = socket.send(text(&message)).await;
            let _ = socket.send(Message::Close(None)).await;
        }));
    }
    let who = Who {
        user_id: ctx.user.id,
        session: ctx.session.id(),
        name: nom_vu(&state, &ctx).await?,
        initials: ctx.user.initials(),
        color: ctx.user.avatar_color.clone(),
        photos: capacites.photos == Some(1),
        textes: capacites.textes == Some(1),
    };
    Ok(ws
        .max_message_size(MAX_MESSAGE)
        .on_upgrade(move |socket| run(socket, state, id, who)))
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

pub(crate) async fn load(
    db: impl sqlx::SqliteExecutor<'_>,
    user: i64,
    id: i64,
) -> AppResult<Option<Loaded>> {
    let row: Option<(String, String, i64, i64)> = sqlx::query_as(
        "SELECT title, body_md, revision, created_at FROM notes
         WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(db)
    .await?;
    row.map(|(title, body_md, revision, created_at)| {
        let cle = super::cle::cle();
        Ok(Loaded {
            title: cle.titre(id, &title)?,
            body_md: cle.texte(id, &body_md)?,
            revision,
            created_at,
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

/// Ce qui empêche le compte d'écrire dans la note, en un message pour sa page ;
/// `None` : il peut. Revérifié en cours de route : un membre retiré de l'espace,
/// une note rangée hors de ses espaces ou passée en lecture seule ferme le canal.
async fn refus(db: &SqlitePool, user: i64, id: i64) -> Option<Value> {
    let gone = Some(json!({ "type": "gone" }));
    if !matches!(crate::signalements::suspendu(db, user).await, Ok(false)) {
        return gone;
    }
    match verrou::verifier(db, user, Element::Note(id)).await {
        Ok(()) => None,
        Err(AppError::Protege(message)) => Some(json!({ "type": "locked", "message": message })),
        Err(_) => gone,
    }
}

fn text(message: &Value) -> Message {
    Message::Text(Utf8Bytes::from(message.to_string()))
}

async fn run(mut socket: WebSocket, state: AppState, note: i64, who: Who) {
    // Lue ici, pas à la demande : réécrite devant de nouveaux lecteurs entre les deux
    // ([`Live::repartir`]), la session repartirait du texte d'avant.
    let Ok(Some(loaded)) = load(&state.db, who.user_id, note).await else {
        let _ = socket.send(Message::Close(None)).await;
        return;
    };
    let (file, mut rx) = File::new(FILE);
    let octets = file.octets();
    let Some((conn, init)) = state.live.join(note, &who, file, &loaded) else {
        let _ = socket.send(text(&json!({ "type": "full" }))).await;
        return;
    };
    // Relu une fois entré : un retrait ou un passage en lecture seule arrivé
    // depuis l'ouverture n'a pas pu prévenir cette page.
    if let Some(message) = state.live.sortir(&state.db, who.user_id, note).await {
        let _ = socket.send(text(&message)).await;
    } else if partir(&mut socket, Message::Text(init)).await {
        // Relue aussi : écrite ailleurs entre l'ouverture et l'entrée.
        state.live.rattraper(&state.db, who.user_id, note).await;
        state.live.signe_de_vie(note, conn);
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
                                    if !partir(&mut socket, Message::Text(pending)).await {
                                        break;
                                    }
                                }
                                break;
                            }
                            let live = &state.live;
                            live.signe_de_vie(note, conn);
                            live.trim(&mut live.rooms(), note);
                        }
                        Message::Close(_) => break,
                        _ => {}
                    }
                }
                outgoing = rx.recv() => {
                    // `None` : la session a été fermée (conflit, note
                    // supprimée), après avoir envoyé son dernier message.
                    let Some(body) = outgoing else { break };
                    let size = body.as_str().len();
                    if !partir(&mut socket, Message::Text(body)).await {
                        break;
                    }
                    octets.fetch_sub(size, Ordering::Relaxed);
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
                    if let Some(message) = refus(&state.db, who.user_id, note).await {
                        let _ = socket.send(text(&message)).await;
                        break;
                    }
                    // Des mots attendent encore : la page à qui ils étaient
                    // confiés n'a pas su les recaler, ou est partie.
                    state.live.offer(note, conn);
                    state.live.signe_de_vie(note, conn);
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

/// La session de la note, si c'est toujours celle de la page `conn` et que le compte
/// n'en a pas été sorti ([`Live::sortir`]).
fn session_de<'a>(
    rooms: &'a mut HashMap<i64, Room>,
    note: i64,
    conn: u64,
    who: &Who,
) -> Option<&'a mut Room> {
    rooms
        .get_mut(&note)
        .filter(|room| conn >= room.premiere && !room.sortis.contains(&who.user_id))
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
    if !matches!(message, Incoming::Cursor { .. } | Incoming::Photo { .. }) {
        state.live.doute(note);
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
            cursor,
        } => {
            if let Some(id) = relay {
                if let Some(message) = refus(&state.db, who.user_id, note).await {
                    return gone(state, note, conn, &message);
                }
                if posee(state, note, conn, who, id, version, &steps, more, cursor).await {
                    return Flow::Continue;
                }
                let end = doc.zip(title);
                return relayed(state, note, conn, who, id, version, steps, end).await;
            }
            if steps.is_empty()
                || steps.len() > MAX_STEPS_PER_MESSAGE
                || client_id.to_string().len() > MAX_CLIENT_ID_CHARS
            {
                return Flow::Continue;
            }
            if let Some(message) = refus(&state.db, who.user_id, note).await {
                return gone(state, note, conn, &message);
            }
            let accepted = {
                let mut rooms = state.live.rooms();
                let Some(room) = session_de(&mut rooms, note, conn, who) else {
                    return Flow::Close;
                };
                // La suite d'un départ refusé : elle s'appuie sur son début.
                let peer = room.peers.get_mut(&conn);
                if let Some(depart) = peer.and_then(|p| p.depart.as_mut())
                    && depart.more
                {
                    depart.extend(texts(&steps), more);
                    return Flow::Continue;
                }
                // Un envoi refait (réponse lente, page qu'on quitte) reprend les
                // étapes déjà reçues de cette page : elles ne comptent qu'une fois.
                // Pendant qu'une page met en place un texte écrit ailleurs, un envoi
                // est traité comme s'il arrivait après lui. Sauf le dernier d'une page qui
                // se ferme : il porte tout le texte, et s'enregistre tout de suite.
                let en_pose = room.en_pose() && doc.is_none() && !more;
                let known = room.authors_since(version).filter(|ids| {
                    !en_pose && ids.len() <= steps.len() && ids.iter().all(|id| *id == client_id)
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
                        depart.extend(texts(&steps), more);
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
                } else {
                    room.append(texts(steps), &client_id)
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
                room.set_cursor(conn, &cursor);
            }
            Flow::Continue
        }
        Incoming::Title { title } => {
            if let Some(message) = refus(&state.db, who.user_id, note).await {
                return gone(state, note, conn, &message);
            }
            let title: String = title.trim().chars().take(TITLE_MAX_CHARS).collect();
            let mut rooms = state.live.rooms();
            if let Some(room) = session_de(&mut rooms, note, conn, who) {
                room.title = title.clone();
                room.titres_avant.clear();
                room.send_others(conn, &json!({ "type": "title", "title": title }));
            }
            Flow::Continue
        }
        Incoming::Save {
            version,
            doc,
            title,
        } => save(state, note, conn, who, version, doc, title).await,
        Incoming::Photo { version, doc } => {
            if let Some(message) = refus(&state.db, who.user_id, note).await {
                return gone(state, note, conn, &message);
            }
            if let Some(room) = session_de(&mut state.live.rooms(), note, conn, who) {
                room.take_photo(conn, version, doc);
            }
            Flow::Continue
        }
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
    let author = {
        let rooms = state.live.rooms();
        rooms
            .get(&note)
            .and_then(|r| r.departs.get(&id))
            .map(|d| d.user_id)
    };
    let allowed = match author {
        Some(user) => refus(&state.db, user, note).await.is_none(),
        None => false,
    };
    let accepted = {
        let mut rooms = state.live.rooms();
        let Some(room) = session_de(&mut rooms, note, conn, who) else {
            return Flow::Close;
        };
        let allowed = allowed && author.is_some_and(|user| !room.sortis.contains(&user));
        // Retirés dès la première réponse valable : jamais ajoutés deux fois.
        // Une réponse faite sur une version dépassée est à refaire.
        let ready = !allowed || steps.is_empty() || version == room.version() && !room.en_pose();
        let depart = if ready {
            room.departs.remove(&id)
        } else {
            None
        };
        let accepted = depart
            .filter(|_| allowed && !steps.is_empty())
            .map(|d| room.append(texts(&steps), &d.client_id));
        if ready {
            room.offer(conn);
        } else {
            state.live.offer_again(note, conn);
        }
        accepted
    };
    match (accepted, end) {
        (Some(version), Some((doc, title))) => {
            save(state, note, conn, who, version, doc, title).await
        }
        _ => Flow::Continue,
    }
}

/// Plus d'accès à la note, ou plus le droit d'y écrire ([`refus`]) : la page est
/// prévenue et le canal se ferme.
fn gone(state: &AppState, note: i64, conn: u64, message: &Value) -> Flow {
    let rooms = state.live.rooms();
    if let Some(peer) = rooms.get(&note).and_then(|r| r.peers.get(&conn)) {
        peer.file.envoyer(message.to_string().into());
    }
    Flow::Close
}

/// Enregistre le Markdown de la note à la version `version`, si aucune plus
/// récente ne l'est déjà. Tout le monde reçoit « saved ».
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
    // Écrite ailleurs entre-temps (Claude, l'API, un éditeur sans connexion en
    // direct) : on relit la note, et on réunit les deux textes.
    for _ in 0..10 {
        let (expected, base, titre, ailleurs) = {
            let mut rooms = state.live.rooms();
            let Some(room) = session_de(&mut rooms, note, conn, who).filter(|r| r.epoch == epoch)
            else {
                return Flow::Close;
            };
            if version != room.version()
                && !(room.saved_version + 1..room.version()).contains(&version)
            {
                // Deux enregistrements se sont croisés : le plus récent reste.
                return Flow::Continue;
            }
            let titre = if room.titres_avant.contains(&title) {
                room.title.clone()
            } else {
                title.clone()
            };
            if doc == room.saved_md && titre == room.saved_title {
                // Rien à écrire (un mot tapé puis effacé), mais l'éditeur attend sa
                // réponse : sans elle, il reste sur « Enregistrement… ».
                room.saved_version = version;
                room.dire_enregistre(time::now());
                if let Some(ailleurs) = room.ailleurs.as_mut() {
                    ailleurs.id = state.live.id();
                    room.confier(Some(conn));
                }
                return Flow::Continue;
            }
            let ailleurs = room.ailleurs.as_ref().map(|a| a.texte.clone());
            (room.revision, room.saved_md.clone(), titre, ailleurs)
        };
        let texte = match &ailleurs {
            Some(ailleurs) => fusion(&base, &doc, ailleurs),
            None => doc.clone(),
        };

        let now = time::now();
        let written = async {
            let mut tx = state.db.begin().await?;
            // Le droit d'écrire se relit une fois le verrou d'écriture pris par l'UPDATE.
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
                if verrou::verifier(&mut *tx, who.user_id, Element::Note(note))
                    .await
                    .is_err()
                {
                    return Ok(None);
                }
                super::historique::garder(&mut tx, note, who.user_id, None, now).await?;
                super::cle::ecrire(&mut tx, note, &titre, &texte).await?;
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
                    room.saved_version = version;
                    room.saved_md = doc;
                    room.saved_title = titre;
                    room.dire_enregistre(now);
                    if let Some(ailleurs) = room.ailleurs.as_mut() {
                        ailleurs.id = state.live.id();
                        ailleurs.texte = texte;
                        room.confier(Some(conn));
                    }
                }
                return Flow::Continue;
            }
            Ok(None) => {
                if let Some(message) = refus(&state.db, who.user_id, note).await {
                    // Lui seul n'y écrit plus : les autres continuent.
                    return gone(state, note, conn, &message);
                }
                let lue = load(&state.db, who.user_id, note).await;
                let mut rooms = state.live.rooms();
                let room = rooms.get_mut(&note).filter(|r| r.epoch == epoch);
                if let (Some(room), Ok(Some(lue))) = (room, lue)
                    && lue.created_at == room.created_at
                    && lue.revision > room.revision
                {
                    room.recevoir(state.live.id(), lue);
                    continue;
                }
            }
            Err(error) => {
                tracing::error!(%error, "enregistrement en direct");
                return Flow::Continue;
            }
        }
        break;
    }
    // Une autre note a pris ce numéro, ou elle est revenue à un ancien état : rien
    // n'est écrasé.
    state
        .live
        .close_room(note, &epoch, &json!({ "type": "conflict" }));
    Flow::Continue
}

/// La page `conn` répond à un texte écrit ailleurs ([`Room::confier`]). Faux : le
/// numéro n'est pas, ou plus, le sien ([`relayed`]).
#[allow(clippy::too_many_arguments)]
async fn posee(
    state: &AppState,
    note: i64,
    conn: u64,
    who: &Who,
    id: u64,
    version: usize,
    steps: &[Value],
    more: bool,
    cursor: Option<Value>,
) -> bool {
    let save_lock = {
        let mut rooms = state.live.rooms();
        match session_de(&mut rooms, note, conn, who) {
            Some(room) if room.ailleurs.as_ref().is_some_and(|a| a.id == id) => {
                Arc::clone(&room.save_lock)
            }
            _ => return false,
        }
    };
    // Un enregistrement en cours finit d'abord : il porte sur le texte d'avant.
    let _saving = save_lock.lock().await;
    let mut rooms = state.live.rooms();
    if let Some(room) = session_de(&mut rooms, note, conn, who)
        && room.poser(conn, id, version, texts(steps), more)
    {
        room.dire_enregistre(time::now());
        let cursor = cursor.filter(|c| c.is_object() && c.to_string().len() <= MAX_CURSOR_CHARS);
        if let (Some(cursor), Some(visite)) = (cursor, room.visite.as_mut()) {
            visite.2 = Some(cursor.clone());
            room.send_cursor(0, &cursor);
        }
    }
    true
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

    fn empty_room() -> Room {
        Room::new(&Loaded {
            title: String::new(),
            body_md: String::new(),
            revision: 0,
            created_at: 0,
        })
    }

    /// Une session de `size` octets d'étapes ; `waits` : avec des mots en attente.
    fn room(size: usize, waits: bool) -> Room {
        let mut room = empty_room();
        room.append(vec!["0".repeat(size)], &json!("a"));
        room.saved_version = room.version();
        if waits {
            room.departs.insert(1, depart(0));
        }
        room
    }

    fn depart(version: usize) -> Depart {
        Depart {
            user_id: 1,
            version,
            client_id: json!("b"),
            steps: vec!["{}".into()],
            size: 2,
            more: false,
        }
    }

    fn who(user_id: i64, photos: bool) -> Who {
        Who {
            user_id,
            session: None,
            name: String::new(),
            initials: String::new(),
            color: String::new(),
            photos,
            textes: photos,
        }
    }

    type Messages = tokio::sync::mpsc::Receiver<Utf8Bytes>;

    fn join(live: &Live, note: i64, photos: bool) -> Option<(u64, Value, Messages)> {
        join_as(live, note, 1, photos)
    }

    fn join_as(live: &Live, note: i64, user: i64, photos: bool) -> Option<(u64, Value, Messages)> {
        let (file, rx) = File::new(FILE);
        let loaded = Loaded {
            title: String::new(),
            body_md: "Bonjour".into(),
            revision: 0,
            created_at: 0,
        };
        let (conn, init) = live.join(note, &who(user, photos), file, &loaded)?;
        Some((conn, serde_json::from_str(init.as_str()).unwrap(), rx))
    }

    /// Les types des messages arrivés.
    fn kinds(rx: &mut Messages) -> Vec<String> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .map(|text| {
                let message: Value = serde_json::from_str(text.as_str()).unwrap();
                message["type"].as_str().unwrap().to_string()
            })
            .collect()
    }

    #[test]
    fn les_mots_en_attente_ne_prennent_pas_toute_la_memoire() {
        let mut rooms = HashMap::from([(1, room(1000, true)), (2, room(1000, false))]);
        assert_eq!(grace_for(&rooms, 1), GRACE_DEPARTS);
        assert_eq!(grace_for(&rooms, 2), GRACE);
        // Des étapes que personne n'a enregistrées attendent aussi.
        rooms.get_mut(&2).unwrap().saved_version = 0;
        assert_eq!(grace_for(&rooms, 2), GRACE_DEPARTS);
        // Une longue séance d'écriture prend trop de place, seule ou avec d'autres.
        rooms.insert(3, room(MAX_HELD, true));
        assert_eq!(grace_for(&rooms, 3), GRACE);
        rooms.remove(&3);
        assert_eq!(grace_for(&rooms, 1), GRACE_DEPARTS);
    }

    #[test]
    fn quarante_personnes_sur_une_note_pas_quarante_et_une() {
        let live = Live::default();
        let peers: Vec<_> = (1..=MAX_PEERS as i64)
            .map(|user| join_as(&live, 1, user, true))
            .collect();
        assert!(peers.iter().all(Option::is_some));
        assert!(join_as(&live, 1, 41, true).is_none());
        assert!(join_as(&live, 2, 41, true).is_some());
    }

    #[test]
    fn un_compte_a_dix_pages_au_plus_sur_une_note() {
        let live = Arc::new(Live::default());
        let mut pages: Vec<_> = (0..MAX_PEERS_PER_USER)
            .map(|_| join(&live, 1, true).expect("page ouverte"))
            .collect();
        assert!(join(&live, 1, true).is_none());
        // Ni les autres personnes, ni ses autres notes ne sont touchées.
        pages.push(join_as(&live, 1, 2, true).unwrap());
        assert!(join(&live, 2, true).is_some());
        // Une page fermée rend sa place.
        live.leave(1, pages[0].0);
        assert!(join(&live, 1, true).is_some());
        assert!(join(&live, 1, true).is_none());
    }

    #[test]
    fn une_note_qui_reprend_un_numero_ne_recoit_pas_les_pages_d_avant() {
        let live = Live::default();
        let (ancienne, _, mut rx) = join(&live, 1, true).unwrap();
        let (file, _rx) = File::new(FILE);
        let loaded = Loaded {
            title: String::new(),
            body_md: "Une autre note".into(),
            revision: 0,
            created_at: 5,
        };
        let (conn, init) = live.join(1, &who(2, true), file, &loaded).unwrap();
        let init: Value = serde_json::from_str(init.as_str()).unwrap();
        assert_eq!(init["doc"], "Une autre note");
        assert_eq!(init["peers"].as_array().unwrap().len(), 1);
        assert_eq!(kinds(&mut rx).last().unwrap(), "gone");
        // Un envoi parti juste avant n'entre pas dans la nouvelle.
        let mut rooms = live.rooms();
        assert!(session_de(&mut rooms, 1, ancienne, &who(1, true)).is_none());
        assert!(session_de(&mut rooms, 1, conn, &who(2, true)).is_some());
    }

    #[test]
    fn une_ecriture_qui_echoue_ne_compte_pas() {
        let live = Live::default();
        let suivi = Suivi {
            note: 1,
            creee: String::new(),
            user: 1,
            app: false,
        };
        live.lue(suivi.clone(), 0, "T", "Lu", false);
        live.ecrite(suivi.clone(), ("T", "Lu"), ("T", "Lu et complété"));
        live.annulee(&suivi, ("T", "Lu et complété"));
        let partie = live.partie_de(&suivi, "Lu et complété", None).unwrap();
        assert_eq!(partie.texte, "Lu");
    }

    #[test]
    fn deux_photos_liberent_les_etapes_d_avant_la_premiere() {
        let live = Live::default();
        let (conn, _, mut rx) = join(&live, 1, true).unwrap();
        let mut rooms = live.rooms();
        let room = rooms.get_mut(&1).unwrap();
        // Une photo que personne n'a demandée ne compte pas.
        room.append(vec!["1".into()], &json!("a"));
        room.take_photo(conn, 1, "faux".into());
        assert!(room.next_photo.is_none());

        let longue = || vec![json!("x".repeat(PHOTO)).to_string()];
        room.append(longue(), &json!("a"));
        assert_eq!(kinds(&mut rx), ["steps", "steps", "photo"]);
        room.take_photo(conn, 2, "P2".into());
        // Rien ne part encore : une page en retard peut avoir besoin de tout.
        assert_eq!((room.base, room.steps.len()), (0, 2));

        room.append(longue(), &json!("b"));
        // Des mots d'avant la photo attendent : leurs étapes restent.
        room.departs.insert(9, depart(1));
        room.take_photo(conn, 3, "P3".into());
        assert_eq!(room.base, 0);
        room.departs.clear();
        room.take_photo(conn, 3, "P3".into());
        assert_eq!((room.base, room.steps.len(), room.version()), (2, 1, 3));
        assert_eq!(
            room.steps_weight,
            steps_weight(&room.steps, &room.client_ids)
        );
        assert!(room.weight() < 2 * PHOTO);
        assert_eq!(room.authors_since(2), Some(&[json!("b")][..]));
        assert_eq!(room.authors_since(1), None);
        assert_eq!(room.authors_since(4), None);
        drop(rooms);

        // Un nouveau venu part de la photo ; une page d'avant la mise à jour, non.
        let (_, init, _rx) = join(&live, 1, true).unwrap();
        assert_eq!((&init["base"], &init["version"]), (&json!(2), &json!(3)));
        assert_eq!((&init["photo"], &init["doc"]), (&json!("P2"), &json!("")));
        assert_eq!(init["steps"].as_array().unwrap().len(), 1);
        assert!(join(&live, 1, false).is_none());
    }

    #[test]
    fn une_page_restee_ouverte_ne_retient_pas_les_etapes() {
        let live = Live::default();
        let (conn, _, _rx) = join(&live, 1, true).unwrap();
        let mut rooms = live.rooms();
        let room = rooms.get_mut(&1).unwrap();
        let longue = || vec![json!("x".repeat(PHOTO)).to_string()];
        room.append(longue(), &json!("a"));
        room.take_photo(conn, 1, "P1".into());
        // Onglet caché pendant qu'un autre écrivait : ses mots attendent.
        room.peers.get_mut(&conn).unwrap().depart = Some(depart(0));
        room.append(longue(), &json!("a"));
        room.take_photo(conn, 2, "P2".into());
        assert_eq!(room.base, 0);
        // Elle a tout reçu et n'a plus rien à envoyer : son curseur le dit.
        room.set_cursor(conn, &json!({}));
        assert!(room.peers[&conn].depart.is_none());
        room.append(longue(), &json!("a"));
        room.take_photo(conn, 3, "P3".into());
        assert_eq!((room.base, room.steps.len()), (1, 2));
        // La suite d'un départ en plusieurs envois n'est pas coupée.
        let mut en_cours = depart(1);
        en_cours.more = true;
        room.peers.get_mut(&conn).unwrap().depart = Some(en_cours);
        room.set_cursor(conn, &json!({}));
        assert!(room.peers[&conn].depart.is_some());
    }

    #[test]
    fn la_note_la_plus_lourde_repart_les_autres_restent() {
        let live = Live::default();
        let (_, _, mut normale) = join(&live, 1, true).unwrap();
        let mut lourdes: Vec<_> = (2..9).map(|n| join(&live, n, true).unwrap().2).collect();
        let mut rooms = live.rooms();
        // Une note seule au-dessus de son plafond.
        rooms.insert(20, room(MAX_ROOM, false));
        live.trim(&mut rooms, 20);
        assert!(!rooms.contains_key(&20));
        // Toutes ensemble : 7 × 7 Mio, plus une que personne ne regarde.
        for n in 2..9 {
            let room = rooms.get_mut(&n).unwrap();
            room.saved_md = "x".repeat(7 * 1024 * 1024 + n as usize);
        }
        rooms.insert(21, room(10, false));
        live.trim(&mut rooms, 1);
        assert!(!rooms.contains_key(&21) && !rooms.contains_key(&8));
        assert_eq!(rooms.len(), 7);
        assert_eq!(kinds(&mut lourdes[6]), ["reset"]);
        assert!(kinds(&mut lourdes[0]).is_empty() && kinds(&mut normale).is_empty());
    }

    #[test]
    fn une_page_qui_ne_lit_plus_est_coupee_sans_perdre_ses_mots() {
        let live = Live::default();
        let (lente, _, _rx) = join(&live, 1, true).unwrap();
        let mut rooms = live.rooms();
        let room = rooms.get_mut(&1).unwrap();
        room.peers.get_mut(&lente).unwrap().depart = Some(depart(0));
        // Les curseurs se perdent, sans la couper.
        for _ in 0..2 * FILE {
            room.send_cursor(0, &json!({}));
        }
        assert!(room.peers.contains_key(&lente));
        for _ in 0..FILE {
            room.send_all(&json!({ "type": "title" }));
        }
        assert!(!room.peers.contains_key(&lente) && room.departs.contains_key(&lente));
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
