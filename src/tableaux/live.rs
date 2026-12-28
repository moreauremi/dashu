//! Le direct d'un tableau : plusieurs personnes dessinent ensemble.
//!
//! La page envoie les objets qu'elle a changés ; le serveur les relit
//! (`super::objets`), garde pour chacun la version gagnante, prévient les
//! autres pages et enregistre. Il est l'**arbitre** : la page à qui il a donné
//! tort reçoit la version gagnante.
//!
//! Un objet supprimé laisse une marque tant que la salle vit, pour qu'une page
//! en retard ne le ramène pas ; la base, elle, ne garde que les objets présents.
//!
//! Rien ne se perd : la page garde ses changements jusqu'à « enregistre », et
//! renvoie au retour d'une coupure ceux qui ne l'étaient pas. Même forme que le
//! canal des notes (`crate::notes::live`) : une minute de grâce, un signe de
//! vie, l'accès revérifié ; et comme la messagerie, une page qui ne lit plus
//! est coupée.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::extract::ws::{Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use governor::DefaultDirectRateLimiter;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tower_sessions::session::Id;

use super::objets::{self, Objet};
use super::{OBJETS_MAX, TABLEAU_MAX};
use crate::AppState;
use crate::appli::editeur::{Cible, canal_ouvert};
use crate::auth::ratelimit::quota;
use crate::auth::session::{self, Ctx};
use crate::notes::live::{nom_vu, same_origin};
use crate::web::{AppError, AppResult};

/// Un message au plus : un seul gros objet. La page découpe au-delà.
const MESSAGE_MAX: usize = objets::OBJET_MAX + 16 * 1024;
/// Objets au plus dans un message.
const LOT_MAX: usize = 500;
/// Une position de curseur tient en deux nombres.
const CURSEUR_MAX: usize = 200;
/// Pages au plus sur un même tableau.
const PAGES_MAX: usize = 40;
/// Pages au plus par compte, tous tableaux réunis, et sur un même tableau.
const PAGES_PAR_COMPTE: usize = 8;
const PAGES_PAR_TABLEAU: usize = 4;
/// Tous les tableaux ouverts réunis : le service a 512 Mo de mémoire.
const OUVERTS_MAX: usize = 48 * 1024 * 1024;
/// Ce que coûte un objet en mémoire, en plus de son JSON.
const OBJET_COUT: usize = 256;
/// Messages, et octets, en attente au plus vers une page : au-delà elle est
/// coupée, et relira tout en revenant.
const FILE: usize = 32;
const FILE_OCTETS: usize = 4 * 1024 * 1024;
/// Le temps qu'une page a pour prendre un message.
const LECTURE: Duration = Duration::from_secs(30);
/// Le temps qu'une page refusée attend son tour pour voir le dessin ; passé ce
/// délai, elle ne reçoit que « complet ».
const REGARD_ATTENTE: Duration = Duration::from_secs(8);
/// Entre un changement et son enregistrement ; plus long au-delà de `GROS`.
const DELAI: Duration = Duration::from_secs(1);
const DELAI_GROS: Duration = Duration::from_secs(5);
const GROS: usize = 256 * 1024;
/// Après un enregistrement manqué.
const REPRISE: Duration = Duration::from_secs(15);
const GRACE: Duration = Duration::from_secs(60);
/// Cloudflare coupe une connexion muette au bout de 100 secondes.
const SIGNE_DE_VIE: Duration = Duration::from_secs(30);

/// Les tableaux ouverts (dans `AppState`).
#[derive(Default)]
pub struct Live {
    salles: Mutex<HashMap<i64, Salle>>,
    /// Pages ouvertes par compte.
    comptes: Mutex<HashMap<i64, usize>>,
    suivant: AtomicU64,
    /// Une lecture et un enregistrement à la fois pour tout le serveur : chacun
    /// tient plusieurs copies d'un tableau en mémoire.
    lecture: tokio::sync::Mutex<()>,
    ecriture: tokio::sync::Mutex<()>,
    /// Un dessin à la fois vers les pages qui attendent une place : chacun est
    /// une copie du tableau, gardée en mémoire jusqu'à ce que la page l'ait lu.
    regard: tokio::sync::Mutex<()>,
}

/// Un tableau ouvert.
struct Salle {
    titre: String,
    objets: HashMap<String, Objet>,
    /// Octets des objets présents.
    octets: usize,
    pages: HashMap<u64, Page>,
    /// Change à chaque arrivée et à chaque départ : la minute de grâce ne ferme
    /// la salle que si personne n'est revenu.
    generation: u64,
    /// Des messages reçus ne sont pas encore enregistrés.
    sale: bool,
    /// Un enregistrement est en route vers la base.
    ecrit: bool,
}

struct Page {
    user: i64,
    nom: String,
    initiales: String,
    couleur: String,
    file: File,
    /// Numéro du dernier envoi reçu de cette page.
    recu: u64,
}

/// Les messages en attente vers une page (les notes en direct aussi).
pub(crate) struct File {
    tx: mpsc::Sender<Utf8Bytes>,
    /// Leurs octets ; la page les retranche une fois le message parti.
    octets: Arc<AtomicUsize>,
}

impl File {
    /// `places` : messages en attente au plus.
    pub(crate) fn new(places: usize) -> (Self, mpsc::Receiver<Utf8Bytes>) {
        let (tx, rx) = mpsc::channel(places);
        let octets = Arc::default();
        (Self { tx, octets }, rx)
    }

    /// Le compteur d'octets, pour la boucle qui vide la file.
    pub(crate) fn octets(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.octets)
    }

    pub(crate) fn en_attente(&self) -> usize {
        self.octets.load(Ordering::Relaxed)
    }

    /// Assez de place pour un message qui peut se perdre.
    pub(crate) fn moitie_libre(&self) -> bool {
        self.tx.capacity() > self.tx.max_capacity() / 2
    }

    /// Faux : la file est pleine.
    pub(crate) fn envoyer(&self, message: Utf8Bytes) -> bool {
        let taille = message.as_str().len();
        let parti = self.octets.fetch_add(taille, Ordering::Relaxed) + taille <= FILE_OCTETS
            && self.tx.try_send(message).is_ok();
        if !parti {
            self.octets.fetch_sub(taille, Ordering::Relaxed);
        }
        parti
    }
}

struct Qui {
    user: i64,
    session: Option<Id>,
    nom: String,
    initiales: String,
    couleur: String,
}

/// Ce qu'il advient d'un envoi, par identifiants.
#[derive(Default, Debug, PartialEq)]
struct Bilan {
    /// À transmettre aux autres pages.
    acceptes: Vec<String>,
    /// Le serveur a mieux : à rendre à la page.
    depasses: Vec<String>,
    /// Le tableau est plein.
    trop: Vec<String>,
}

impl Salle {
    /// Un objet rangé que `objets` n'accepte plus est laissé de côté.
    fn new(titre: String, liste: &[Value]) -> Self {
        let total = liste.len();
        let objets: HashMap<_, _> = liste.iter().filter_map(objets::lire).collect();
        if objets.len() < total {
            tracing::warn!(
                perdus = total - objets.len(),
                "tableau : objets rangés illisibles"
            );
        }
        let mut salle = Self {
            titre,
            objets,
            octets: 0,
            pages: HashMap::new(),
            generation: 0,
            sale: false,
            ecrit: false,
        };
        salle.octets = salle.vivants().map(poids).sum();
        salle
    }

    fn vivants(&self) -> impl Iterator<Item = &Objet> {
        self.objets.values().filter(|o| !o.supprime)
    }

    /// Personne dessus, et tout est en base : peut quitter la mémoire.
    fn libre(&self) -> bool {
        self.pages.is_empty() && !self.sale && !self.ecrit
    }

    /// Ce que le tableau occupe en mémoire, marques de suppression comprises.
    fn memoire(&self) -> usize {
        self.octets + self.objets.len() * OBJET_COUT
    }

    /// `place` : ce que tous les tableaux ouverts peuvent encore prendre.
    fn recevoir(&mut self, recus: Vec<(String, Objet)>, mut place: usize) -> Bilan {
        let mut bilan = Bilan::default();
        let mut nombre = self.vivants().count();
        for (id, objet) in recus {
            let actuel = self.objets.get(&id);
            if let Some(actuel) = actuel
                && !objet.bat(actuel)
            {
                if (actuel.version, actuel.nonce) != (objet.version, objet.nonce) {
                    bilan.depasses.push(id);
                }
                continue;
            }
            // Supprimé avant d'avoir été vu par quiconque : rien à retenir.
            if actuel.is_none() && objet.supprime {
                continue;
            }
            let avant = actuel.map_or(0, poids);
            let apres = poids(&objet);
            let en_plus = usize::from(apres > 0 && avant == 0);
            let cout = if actuel.is_none() { OBJET_COUT } else { 0 };
            let grandit = (apres + cout).saturating_sub(avant);
            if apres > avant
                && (self.octets - avant + apres > TABLEAU_MAX
                    || nombre + en_plus > OBJETS_MAX
                    || grandit > place)
            {
                bilan.trop.push(id);
                continue;
            }
            place = place.saturating_sub(grandit);
            self.octets = self.octets - avant + apres;
            nombre = nombre + en_plus - usize::from(apres == 0 && avant > 0);
            self.objets.insert(id.clone(), objet);
            bilan.acceptes.push(id);
        }
        // raccourci : trop de marques, on les oublie toutes ; une page coupée
        // depuis pourrait alors ramener un objet supprimé.
        if self.objets.len() > 2 * OBJETS_MAX {
            self.objets.retain(|_, o| !o.supprime);
        }
        bilan
    }

    /// Une liste JSON d'objets, dans l'ordre de la pile (`index`).
    fn json<'a>(objets: impl Iterator<Item = (&'a String, &'a Objet)>) -> String {
        let mut objets: Vec<_> = objets.collect();
        objets.sort_by(|a, b| (&a.1.index, a.0).cmp(&(&b.1.index, b.0)));
        let textes: Vec<&str> = objets.iter().map(|(_, o)| o.json.as_str()).collect();
        format!("[{}]", textes.join(","))
    }

    fn json_de(&self, ids: &[String]) -> String {
        Self::json(ids.iter().filter_map(|id| self.objets.get_key_value(id)))
    }

    fn contenu(&self) -> String {
        Self::json(self.objets.iter().filter(|(_, o)| !o.supprime))
    }

    fn presents(&self) -> Value {
        let mut pages: Vec<_> = self.pages.iter().collect();
        pages.sort_by_key(|(id, _)| **id);
        pages
            .into_iter()
            .map(|(id, p)| json!({ "id": id, "nom": p.nom, "initiales": p.initiales, "couleur": p.couleur }))
            .collect()
    }

    /// Envoie à toutes les pages sauf `sauf`. Une file pleine coupe la page :
    /// sa boucle voit sa file fermée, puis sort (`Live::sortir`).
    fn diffuser(&mut self, sauf: Option<u64>, message: String) {
        let message = Utf8Bytes::from(message);
        self.pages
            .retain(|id, p| Some(*id) == sauf || p.file.envoyer(message.clone()));
    }

    /// Un curseur se perd sans dommage : il ne prend que la moitié d'une file.
    fn curseur(&self, page: u64, x: f64, y: f64) {
        let message = json!({ "type": "curseur", "page": page, "x": x, "y": y });
        let message = Utf8Bytes::from(message.to_string());
        for (id, p) in &self.pages {
            if *id != page && p.file.moitie_libre() {
                p.file.envoyer(message.clone());
            }
        }
    }

    fn repondre(&mut self, page: u64, message: String) {
        if let Some(p) = self.pages.get(&page)
            && !p.file.envoyer(message.into())
        {
            self.pages.remove(&page);
        }
    }
}

/// Octets d'un objet dans le contenu rangé, virgule comprise.
fn poids(objet: &Objet) -> usize {
    if objet.supprime {
        0
    } else {
        objet.json.len() + 1
    }
}

/// Un gros tableau s'enregistre moins souvent.
fn delai(octets: usize) -> Duration {
    if octets > GROS { DELAI_GROS } else { DELAI }
}

/// Relit un envoi : les objets acceptés, et les identifiants des autres. Un
/// objet ne compte qu'une fois par envoi.
fn relire(objets: &[Value]) -> (Vec<(String, Objet)>, Vec<String>) {
    let mut vus = HashSet::new();
    let mut lus = Vec::with_capacity(objets.len());
    let mut refuses = Vec::new();
    for objet in objets {
        let Some(id) = objets::identifiant(objet).filter(|id| vus.insert(*id)) else {
            continue;
        };
        match objets::lire(objet) {
            Some(lu) => lus.push(lu),
            None => refuses.push(id.to_string()),
        }
    }
    (lus, refuses)
}

fn message_objets(liste: &str) -> String {
    format!(r#"{{"type":"objets","objets":{liste}}}"#)
}

/// La place d'une page dans le nombre permis à son compte, rendue quand la page
/// s'en va, quelle qu'en soit la raison.
struct Place {
    live: Arc<Live>,
    user: i64,
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Entry::Occupied(mut siennes) = self.live.comptes().entry(self.user) {
            *siennes.get_mut() -= 1;
            if *siennes.get() == 0 {
                siennes.remove();
            }
        }
    }
}

impl Live {
    /// `None` : le compte a déjà toutes ses pages.
    fn reserver(self: &Arc<Self>, user: i64) -> Option<Place> {
        let mut comptes = self.comptes();
        let siennes = comptes.entry(user).or_default();
        if *siennes >= PAGES_PAR_COMPTE {
            return None;
        }
        *siennes += 1;
        Some(Place {
            live: Arc::clone(self),
            user,
        })
    }

    fn salles(&self) -> MutexGuard<'_, HashMap<i64, Salle>> {
        // Un verrou empoisonné garde des données cohérentes : sections
        // courtes, sans `await`.
        self.salles.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// La place qui reste à tous les tableaux ouverts.
    fn place(salles: &HashMap<i64, Salle>) -> usize {
        OUVERTS_MAX.saturating_sub(salles.values().map(Salle::memoire).sum())
    }

    fn comptes(&self) -> MutexGuard<'_, HashMap<i64, usize>> {
        self.comptes.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Entre dans la salle, ouverte au besoin avec `titre` et `contenu`. Rend
    /// le numéro de la page et le message d'accueil ; `None` : complet.
    fn entrer(
        &self,
        tableau: i64,
        qui: &Qui,
        file: File,
        titre: String,
        contenu: &str,
    ) -> Option<(u64, String)> {
        let mut salles = self.salles();
        if !salles.contains_key(&tableau) {
            let nouvelle = match serde_json::from_str::<Vec<Value>>(contenu) {
                Ok(liste) => Salle::new(titre, &liste),
                // Jamais ouvert vide à la place : le premier trait l'écraserait.
                Err(erreur) => {
                    tracing::error!(%erreur, "tableau : contenu rangé illisible");
                    return None;
                }
            };
            // La place manque : ceux que plus personne ne regarde la rendent.
            if nouvelle.memoire() > Self::place(&salles) {
                salles.retain(|_, s| !s.libre());
            }
            if nouvelle.memoire() > Self::place(&salles) {
                tracing::warn!("tableaux : trop de tableaux ouverts en même temps");
                return None;
            }
            salles.insert(tableau, nouvelle);
        }
        let salle = salles.get_mut(&tableau)?;
        let siennes = salle.pages.values().filter(|p| p.user == qui.user);
        if salle.pages.len() >= PAGES_MAX || siennes.count() >= PAGES_PAR_TABLEAU {
            return None;
        }
        let page = self.suivant.fetch_add(1, Ordering::Relaxed) + 1;
        salle.pages.insert(
            page,
            Page {
                user: qui.user,
                nom: qui.nom.clone(),
                initiales: qui.initiales.clone(),
                couleur: qui.couleur.clone(),
                file,
                recu: 0,
            },
        );
        salle.generation += 1;
        let presents = salle.presents();
        salle.diffuser(
            Some(page),
            json!({ "type": "presents", "presents": presents }).to_string(),
        );
        // Les marques des objets supprimés en font partie : une page qui
        // revient les retire.
        let accueil = format!(
            r#"{{"type":"accueil","moi":{page},"titre":{},"presents":{presents},"objets":{}}}"#,
            Value::from(salle.titre.as_str()),
            Salle::json(salle.objets.iter()),
        );
        Some((page, accueil))
    }

    /// Le message « complet » d'une page refusée par une salle ouverte : le
    /// titre et les objets présents, de quoi regarder en attendant. La salle n'en
    /// sait rien : la page n'y entre pas. `None` : pas de salle ouverte.
    fn regarder(&self, tableau: i64) -> Option<String> {
        let salles = self.salles();
        let salle = salles.get(&tableau)?;
        Some(format!(
            r#"{{"type":"complet","titre":{},"objets":{}}}"#,
            Value::from(salle.titre.as_str()),
            salle.contenu(),
        ))
    }

    fn sortir(self: &Arc<Self>, tableau: i64, page: u64) {
        let mut salles = self.salles();
        let Some(salle) = salles.get_mut(&tableau) else {
            return;
        };
        salle.pages.remove(&page);
        salle.generation += 1;
        if !salle.pages.is_empty() {
            let presents = salle.presents();
            salle.diffuser(
                None,
                json!({ "type": "presents", "presents": presents }).to_string(),
            );
            return;
        }
        let generation = salle.generation;
        let live = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(GRACE).await;
                let mut salles = live.salles();
                match salles.get(&tableau) {
                    Some(s) if s.pages.is_empty() && s.generation == generation => {
                        // Pas encore enregistré (base occupée) : on attend.
                        if !s.libre() {
                            continue;
                        }
                        salles.remove(&tableau);
                    }
                    _ => {}
                }
                return;
            }
        });
    }

    /// Le titre vient de changer (`pages::renommer`).
    pub fn titre(&self, tableau: i64, titre: &str) {
        if let Some(salle) = self.salles().get_mut(&tableau) {
            salle.titre = titre.to_string();
            salle.diffuser(None, json!({ "type": "titre", "titre": titre }).to_string());
        }
    }

    /// Tableaux ouverts (pour les tests).
    pub fn ouverts(&self) -> usize {
        self.salles().len()
    }
}

/// Enregistre `delai` après, avec tout ce qui sera arrivé d'ici là.
fn planifier(state: &AppState, tableau: i64, delai: Duration) {
    let state = state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(delai).await;
        enregistrer(&state, tableau).await;
    });
}

async fn enregistrer(state: &AppState, tableau: i64) {
    let _seul = state.tableaux.ecriture.lock().await;
    let (contenu, recus) = {
        let mut salles = state.tableaux.salles();
        let Some(salle) = salles.get_mut(&tableau).filter(|s| s.sale) else {
            return;
        };
        salle.sale = false;
        salle.ecrit = true;
        let recus: Vec<(u64, u64)> = salle.pages.iter().map(|(id, p)| (*id, p.recu)).collect();
        (salle.contenu(), recus)
    };
    let fait = super::enregistrer(&state.db, tableau, &contenu).await;
    let mut salles = state.tableaux.salles();
    let Some(salle) = salles.get_mut(&tableau) else {
        return;
    };
    salle.ecrit = false;
    match fait {
        Ok(true) => {
            for (page, n) in recus {
                salle.repondre(page, json!({ "type": "enregistre", "n": n }).to_string());
            }
        }
        // Effacé pour de bon : plus rien à garder.
        Ok(false) => {
            salle.diffuser(None, json!({ "type": "parti" }).to_string());
            salles.remove(&tableau);
        }
        Err(erreur) => {
            tracing::error!(%erreur, "tableau : enregistrement impossible, nouvel essai");
            // Déjà `sale` : un envoi arrivé entre-temps a planifié le sien.
            if !std::mem::replace(&mut salle.sale, true) {
                planifier(state, tableau, REPRISE);
            }
        }
    }
}

/// Messages de la page.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Recu {
    /// `n` : numéro croissant, rendu par « enregistre ».
    Objets {
        n: u64,
        objets: Vec<Value>,
    },
    Curseur {
        x: f64,
        y: f64,
    },
}

/// `GET /tableaux/{id}/live`
pub async fn socket(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> AppResult<Response> {
    // Un GET qui ouvre l'écriture : la page d'un compte en lecture seule ne
    // l'ouvre pas, elle lit le tableau une fois (`pages::exporter`).
    if ctx.lecture_seule {
        return Err(AppError::LectureSeule);
    }
    if !same_origin(&headers, &state.config.base_url) {
        return Err(AppError::Forbidden);
    }
    super::trouver(&state.db, ctx.user.id, id).await?;
    let qui = Qui {
        user: ctx.user.id,
        session: ctx.session.id(),
        nom: nom_vu(&state, &ctx).await?,
        initiales: ctx.user.initials(),
        couleur: ctx.user.avatar_color.clone(),
    };
    Ok(ws
        .max_message_size(MESSAGE_MAX)
        .on_upgrade(move |socket| suivre(socket, state, id, qui)))
}

/// Pourquoi une page est coupée.
enum Coupure {
    /// Session finie ou réseau : la page se reconnecte, ou finit à la connexion.
    Session,
    /// Plus d'accès : tableau supprimé, espace quitté, module éteint, essai fini.
    Parti,
}

/// Le compte peut-il encore écrire dans ce tableau ? Relu à chaque envoi et à
/// chaque signe de vie. La session est celle du site, ou celle de l'app iPhone
/// limitée à ce tableau ; celle d'une note ou d'un autre tableau ne vaut rien.
async fn verifier(state: &AppState, qui: &Qui, tableau: i64) -> Result<(), Coupure> {
    if !session::vaut_encore(state, qui.session, qui.user).await
        && !canal_ouvert(state, qui.session, qui.user, Cible::Tableau(tableau)).await
    {
        return Err(Coupure::Session);
    }
    let permis = async {
        let coupes = crate::registry::cut(&state.db, qui.user).await?;
        let essai = crate::essai::fin(&state.db, qui.user).await?;
        super::trouver(&state.db, qui.user, tableau).await?;
        AppResult::Ok(
            !coupes.contains(&"tableaux")
                && !crate::essai::termine(state.config.stripe.is_some(), essai, crate::time::now()),
        )
    };
    match permis.await {
        Ok(true) => Ok(()),
        Ok(false) | Err(AppError::NotFound) => Err(Coupure::Parti),
        // La base ne répond pas : la page reviendra.
        Err(_) => Err(Coupure::Session),
    }
}

async fn suivre(mut socket: WebSocket, state: AppState, tableau: i64, qui: Qui) {
    let Some(_place) = state.tableaux.reserver(qui.user) else {
        partir(&mut socket, texte(json!({ "type": "complet" }))).await;
        return;
    };
    let seule = state.tableaux.lecture.lock().await;
    let charge = async {
        let titre = super::trouver(&state.db, qui.user, tableau).await?.titre;
        AppResult::Ok((titre, super::contenu(&state.db, tableau).await?))
    };
    let (titre, contenu) = match charge.await {
        Ok(charge) => charge,
        Err(erreur) => {
            tracing::error!(?erreur, "tableau : lecture impossible");
            return;
        }
    };
    let (file, mut rx) = File::new(FILE);
    let octets = file.octets();
    let entree = state.tableaux.entrer(tableau, &qui, file, titre, &contenu);
    drop(contenu);
    drop(seule);
    let Some((page, accueil)) = entree else {
        complet(&mut socket, &state, tableau).await;
        return;
    };
    let coupure = if partir(&mut socket, Message::Text(accueil.into())).await {
        boucle(&mut socket, &mut rx, &octets, &state, tableau, page, &qui).await
    } else {
        Coupure::Session
    };
    drop(rx);
    state.tableaux.sortir(tableau, page);
    // Ce que cette page vient d'envoyer n'attend pas.
    enregistrer(&state, tableau).await;
    if matches!(coupure, Coupure::Parti) {
        partir(&mut socket, texte(json!({ "type": "parti" }))).await;
    }
    partir(&mut socket, Message::Close(None)).await;
}

/// Le tableau n'a pas de place pour cette page : elle voit le dessin tel qu'il
/// est, sans y entrer, et revient.
async fn complet(socket: &mut WebSocket, state: &AppState, tableau: i64) {
    // La page garde son tour jusqu'à la fin de l'envoi.
    let tour = tokio::time::timeout(REGARD_ATTENTE, state.tableaux.regard.lock()).await;
    let dessin = if tour.is_ok() {
        state.tableaux.regarder(tableau)
    } else {
        None
    };
    let message = match dessin {
        Some(dessin) => Message::Text(dessin.into()),
        None => texte(json!({ "type": "complet" })),
    };
    partir(socket, message).await;
}

/// Faux : la page est partie, ou ne lit plus.
pub(crate) async fn partir(socket: &mut WebSocket, message: Message) -> bool {
    matches!(
        tokio::time::timeout(LECTURE, socket.send(message)).await,
        Ok(Ok(()))
    )
}

fn texte(message: Value) -> Message {
    Message::Text(message.to_string().into())
}

async fn boucle(
    socket: &mut WebSocket,
    rx: &mut mpsc::Receiver<Utf8Bytes>,
    octets: &AtomicUsize,
    state: &AppState,
    tableau: i64,
    page: u64,
    qui: &Qui,
) -> Coupure {
    // La page envoie au plus 7 fois par seconde, et ses curseurs 12 fois.
    let envois = DefaultDirectRateLimiter::direct(quota(60, Duration::from_millis(100)));
    let curseurs = DefaultDirectRateLimiter::direct(quota(30, Duration::from_millis(50)));
    let mut signe = tokio::time::interval(SIGNE_DE_VIE);
    signe.tick().await;
    // Un iPhone entré dans un tunnel ne ferme rien.
    let mut vivant = true;
    loop {
        tokio::select! {
            recu = socket.recv() => {
                let Some(Ok(message)) = recu else { return Coupure::Session };
                vivant = true;
                let corps = match message {
                    Message::Text(corps) => corps,
                    Message::Close(_) => return Coupure::Session,
                    _ => continue,
                };
                if corps.as_str().len() <= CURSEUR_MAX
                    && let Ok(Recu::Curseur { x, y }) = serde_json::from_str(corps.as_str())
                {
                    if curseurs.check().is_ok()
                        && let Some(salle) = state.tableaux.salles().get(&tableau)
                    {
                        salle.curseur(page, x, y);
                    }
                    continue;
                }
                // Trop vite : coupée, elle renverra tout en revenant.
                if envois.check().is_err() {
                    return Coupure::Session;
                }
                if let Err(coupure) = verifier(state, qui, tableau).await {
                    return coupure;
                }
                // Lu une fois l'accès vérifié. Un message illisible est ignoré :
                // la session des autres continue.
                if let Ok(Recu::Objets { n, objets }) = serde_json::from_str(corps.as_str()) {
                    if objets.len() > LOT_MAX {
                        return Coupure::Session;
                    }
                    recevoir(state, tableau, page, n, &objets);
                }
            }
            envoi = rx.recv() => {
                // `None` : la salle a coupé cette page, ou s'est fermée.
                let Some(corps) = envoi else { return Coupure::Session };
                let taille = corps.as_str().len();
                if !partir(socket, Message::Text(corps)).await {
                    return Coupure::Session;
                }
                octets.fetch_sub(taille, Ordering::Relaxed);
            }
            _ = signe.tick() => {
                if !std::mem::replace(&mut vivant, false) {
                    return Coupure::Session;
                }
                if let Err(coupure) = verifier(state, qui, tableau).await {
                    return coupure;
                }
                if !partir(socket, Message::Ping(Default::default())).await {
                    return Coupure::Session;
                }
            }
        }
    }
}

/// Un envoi d'objets : relire, arbitrer, prévenir, planifier l'enregistrement.
fn recevoir(state: &AppState, tableau: i64, page: u64, n: u64, objets: &[Value]) {
    let (lus, refuses) = relire(objets);
    let mut salles = state.tableaux.salles();
    let place = Live::place(&salles);
    let Some(salle) = salles.get_mut(&tableau) else {
        return;
    };
    let bilan = salle.recevoir(lus, place);
    if !bilan.acceptes.is_empty() {
        let message = message_objets(&salle.json_de(&bilan.acceptes));
        salle.diffuser(Some(page), message);
    }
    if !bilan.depasses.is_empty() {
        let message = message_objets(&salle.json_de(&bilan.depasses));
        salle.repondre(page, message);
    }
    // La page remet la version du serveur, ou retire l'objet s'il n'en a pas.
    for (raison, ids) in [("plein", &bilan.trop), ("objet", &refuses)] {
        if !ids.is_empty() {
            let message = format!(
                r#"{{"type":"refus","n":{n},"raison":"{raison}","ids":{},"objets":{}}}"#,
                Value::from(ids.clone()),
                salle.json_de(ids),
            );
            salle.repondre(page, message);
        }
    }
    if let Some(p) = salle.pages.get_mut(&page) {
        p.recu = n;
    }
    if !std::mem::replace(&mut salle.sale, true) {
        planifier(state, tableau, delai(salle.octets));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn objet(id: &str, version: u64, nonce: u64, taille: usize) -> (String, Objet) {
        let supprime = taille == 0;
        (
            id.to_string(),
            Objet {
                version,
                nonce,
                supprime,
                index: format!("a{id}"),
                json: "0".repeat(taille.max(1)),
            },
        )
    }

    impl Salle {
        fn prendre(&mut self, recus: Vec<(String, Objet)>) -> Bilan {
            self.recevoir(recus, OUVERTS_MAX)
        }
    }

    fn qui(user: i64) -> Qui {
        Qui {
            user,
            session: None,
            nom: String::new(),
            initiales: String::new(),
            couleur: String::new(),
        }
    }

    const UN_OBJET: &str = r#"[{"id":"a","type":"ellipse","version":1,"versionNonce":1,"x":0,"y":0,"width":1,"height":1}]"#;

    fn entrer(live: &Live, tableau: i64, user: i64) -> Option<(u64, mpsc::Receiver<Utf8Bytes>)> {
        let (file, rx) = File::new(FILE);
        let (page, _) = live.entrer(tableau, &qui(user), file, String::new(), UN_OBJET)?;
        Some((page, rx))
    }

    fn salle() -> Salle {
        Salle::new(String::new(), &[])
    }

    #[test]
    fn le_serveur_garde_la_version_gagnante_et_rend_les_autres() {
        let mut s = salle();
        assert_eq!(s.prendre(vec![objet("1", 2, 5, 3)]).acceptes, ["1"]);
        // Plus vieux, ou à égalité avec un plus grand nonce : rendu à la page.
        assert_eq!(s.prendre(vec![objet("1", 1, 1, 3)]).depasses, ["1"]);
        assert_eq!(s.prendre(vec![objet("1", 2, 6, 3)]).depasses, ["1"]);
        // Le même, renvoyé après une coupure : rien à dire à personne.
        assert_eq!(s.prendre(vec![objet("1", 2, 5, 3)]), Bilan::default());
        assert_eq!(s.prendre(vec![objet("1", 2, 4, 3)]).acceptes, ["1"]);
    }

    #[test]
    fn un_objet_supprime_ne_revient_pas() {
        let mut s = salle();
        s.prendre(vec![objet("1", 1, 1, 3), objet("2", 1, 1, 3)]);
        assert_eq!(s.prendre(vec![objet("1", 2, 1, 0)]).acceptes, ["1"]);
        assert_eq!(s.prendre(vec![objet("1", 1, 1, 3)]).depasses, ["1"]);
        assert_eq!(s.contenu(), "[000]");
        // Jamais vu et déjà supprimé : ignoré.
        assert_eq!(s.prendre(vec![objet("9", 2, 1, 0)]), Bilan::default());
    }

    #[test]
    fn un_tableau_plein_refuse_ce_qui_grossit_seulement() {
        let mut s = salle();
        let moitie = TABLEAU_MAX / 2 - 1;
        s.prendre(vec![objet("1", 1, 1, moitie), objet("2", 1, 1, moitie)]);
        assert_eq!(s.octets, TABLEAU_MAX);
        assert_eq!(s.prendre(vec![objet("3", 1, 1, 1)]).trop, ["3"]);
        assert_eq!(s.prendre(vec![objet("1", 2, 1, moitie + 1)]).trop, ["1"]);
        assert_eq!(s.prendre(vec![objet("1", 2, 1, 5)]).acceptes, ["1"]);
        assert_eq!(s.prendre(vec![objet("3", 1, 1, 1)]).acceptes, ["3"]);
    }

    #[test]
    fn le_nombre_d_objets_est_borne() {
        let mut s = salle();
        let tous = (0..=OBJETS_MAX).map(|n| objet(&n.to_string(), 1, 1, 1));
        let bilan = s.prendre(tous.collect());
        assert_eq!((bilan.acceptes.len(), bilan.trop.len()), (OBJETS_MAX, 1));
        // En supprimer un fait de la place, dans le même envoi.
        let bilan = s.prendre(vec![objet("0", 2, 1, 0), objet("x", 1, 1, 1)]);
        assert_eq!(bilan.acceptes, ["0", "x"]);
    }

    #[test]
    fn les_objets_sont_ranges_dans_l_ordre_de_la_pile() {
        let mut s = salle();
        let mut bas = objet("z", 1, 1, 1);
        bas.1.index = "Zz".into();
        s.prendre(vec![objet("2", 1, 1, 3), objet("1", 1, 1, 2), bas]);
        assert_eq!(s.contenu(), "[0,00,000]");
    }

    #[test]
    fn un_objet_compte_une_fois_par_envoi() {
        let bon = json!({
            "id": "a", "type": "ellipse", "version": 1, "versionNonce": 1,
            "x": 0, "y": 0, "width": 1, "height": 1,
        });
        let mauvais = json!({ "id": "b", "type": "image", "version": 1, "versionNonce": 1 });
        let envoi = [
            bon.clone(),
            mauvais.clone(),
            bon,
            mauvais,
            json!({ "id": "?" }),
        ];
        let (lus, refuses) = relire(&envoi);
        assert_eq!(lus.len(), 1);
        assert_eq!(refuses, ["b"]);
    }

    #[test]
    fn tous_les_tableaux_ouverts_partagent_une_meme_place() {
        let mut s = salle();
        let place = 3 + 1 + OBJET_COUT;
        assert_eq!(s.recevoir(vec![objet("1", 1, 1, 3)], place).acceptes, ["1"]);
        assert_eq!(s.memoire(), place);
        // Plus de place : ni ajout, ni agrandissement ; réduire et supprimer, oui.
        assert_eq!(s.recevoir(vec![objet("2", 1, 1, 1)], 0).trop, ["2"]);
        assert_eq!(s.recevoir(vec![objet("1", 2, 1, 4)], 0).trop, ["1"]);
        assert_eq!(s.recevoir(vec![objet("1", 2, 1, 2)], 0).acceptes, ["1"]);
        assert_eq!(s.recevoir(vec![objet("1", 3, 1, 0)], 0).acceptes, ["1"]);
        assert_eq!(s.octets, 0);
        // La place se compte au fil d'un même envoi.
        let deux = vec![objet("3", 1, 1, 3), objet("4", 1, 1, 3)];
        assert_eq!(s.recevoir(deux, place).trop, ["4"]);
    }

    #[test]
    fn un_compte_ouvre_un_nombre_borne_de_pages() {
        let live = Arc::new(Live::default());
        let mut places: Vec<_> = (0..PAGES_PAR_COMPTE)
            .map(|_| live.reserver(1).expect("place libre"))
            .collect();
        assert!(live.reserver(1).is_none());
        assert!(live.reserver(2).is_some());
        // Une page partie rend sa place, et une seule.
        places.pop();
        places.push(live.reserver(1).expect("place rendue"));
        assert!(live.reserver(1).is_none());
        drop(places);
        assert!(live.comptes().is_empty());
        // Sur un même tableau, quatre.
        let _pages: Vec<_> = (0..PAGES_PAR_TABLEAU)
            .map(|_| entrer(&live, 1, 1).expect("page ouverte"))
            .collect();
        assert!(entrer(&live, 1, 1).is_none());
        assert!(entrer(&live, 1, 2).is_some());
    }

    #[test]
    fn un_tableau_sans_personne_laisse_sa_place() {
        let live = Live::default();
        let pleine = || {
            let mut s = salle();
            s.octets = OUVERTS_MAX;
            s
        };
        live.salles().insert(1, pleine());
        assert!(entrer(&live, 2, 1).is_some());
        assert!(!live.salles().contains_key(&1));
        // Pas encore en base, ou encore regardé : il reste.
        let retenues: [fn(&mut Salle); 2] = [|s| s.sale = true, |s| s.ecrit = true];
        for retenir in retenues {
            let live = Live::default();
            let mut s = pleine();
            retenir(&mut s);
            live.salles().insert(1, s);
            assert!(entrer(&live, 2, 1).is_none());
            assert_eq!(live.ouverts(), 1);
        }
        let live = Live::default();
        let _page = entrer(&live, 1, 1).unwrap();
        live.salles().get_mut(&1).unwrap().octets = OUVERTS_MAX;
        assert!(entrer(&live, 2, 1).is_none());
        // Un tableau déjà ouvert s'ouvre toujours.
        assert!(entrer(&live, 1, 2).is_some());
    }

    #[test]
    fn une_page_refusee_voit_le_dessin_sans_entrer() {
        let live = Live::default();
        let (file, rx) = File::new(FILE);
        live.entrer(1, &qui(1), file, "Plan".into(), UN_OBJET)
            .unwrap();
        let mut files = vec![rx];
        for user in 2..=PAGES_MAX as i64 {
            files.push(entrer(&live, 1, user).expect("place libre").1);
            // Les pages lisent : sans cela, la file de la première se remplirait.
            files
                .iter_mut()
                .for_each(|rx| while rx.try_recv().is_ok() {});
        }
        assert!(entrer(&live, 1, 99).is_none());
        let vue: Value = serde_json::from_str(&live.regarder(1).unwrap()).unwrap();
        assert_eq!(vue["type"], "complet");
        assert_eq!(vue["titre"], "Plan");
        assert_eq!(vue["objets"].as_array().unwrap().len(), 1);
        // La page refusée n'entre pas : la salle n'a ni sa page ni son compte.
        let salles = live.salles();
        assert_eq!(salles[&1].pages.len(), PAGES_MAX);
        assert!(salles[&1].pages.values().all(|p| p.user != 99));
        drop(salles);
        // Un objet supprimé n'est plus dans le dessin ; un tableau fermé n'en a pas.
        live.salles()
            .get_mut(&1)
            .unwrap()
            .prendre(vec![objet("a", 2, 1, 0)]);
        let vue: Value = serde_json::from_str(&live.regarder(1).unwrap()).unwrap();
        assert!(vue["objets"].as_array().unwrap().is_empty());
        assert!(live.regarder(2).is_none());
    }

    #[test]
    fn une_page_refusee_au_compte_plein_voit_aussi_le_dessin() {
        let live = Live::default();
        let _pages: Vec<_> = (0..PAGES_PAR_TABLEAU)
            .map(|_| entrer(&live, 1, 1).unwrap())
            .collect();
        assert!(entrer(&live, 1, 1).is_none());
        assert!(live.regarder(1).is_some());
    }

    #[test]
    fn une_page_qui_ne_lit_plus_est_coupee() {
        let live = Live::default();
        let (lente, _rx) = entrer(&live, 1, 1).unwrap();
        let mut salles = live.salles();
        let salle = salles.get_mut(&1).unwrap();
        // Les curseurs ne la coupent pas : ils se perdent.
        for _ in 0..FILE {
            salle.curseur(0, 1.0, 2.0);
        }
        assert!(salle.pages.contains_key(&lente));
        for _ in 0..FILE {
            salle.diffuser(None, "x".to_string());
        }
        assert!(!salle.pages.contains_key(&lente));
        // En octets aussi, bien avant le nombre de messages.
        let (file, _rx) = File::new(FILE);
        assert!(file.envoyer("x".repeat(FILE_OCTETS - 1).into()));
        assert!(file.envoyer("x".into()));
        assert!(!file.envoyer("x".into()));
    }

    #[test]
    fn un_gros_tableau_s_enregistre_moins_souvent() {
        assert_eq!(delai(GROS), DELAI);
        assert_eq!(delai(GROS + 1), DELAI_GROS);
    }
}
