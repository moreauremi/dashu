//! Le canal en direct de la messagerie : un WebSocket par page ouverte, rangé
//! par compte (`crate::notes::live`, lui, range par note et arbitre des
//! étapes d'édition).
//!
//! Il ne fait que prévenir : tout est déjà en base. Pas de minute de grâce
//! donc : une page qui se reconnecte relit sa liste et sa conversation. Les
//! destinataires sont relus en base à chaque envoi (`super::diffuser`) : un
//! départ, un compte supprimé ou suspendu ne reçoit plus rien tout de suite.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, Utf8Bytes, WebSocket};
use governor::DefaultKeyedRateLimiter;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tower_sessions::session::Id;

use crate::AppState;
use crate::auth::ratelimit::quota;

/// Signe de vie et nouvelle vérification de la session (Cloudflare coupe une
/// connexion muette au bout de 100 secondes).
const SIGNE_DE_VIE: Duration = Duration::from_secs(30);
/// Messages en attente au plus : une page qui ne lit plus est coupée, elle
/// relira tout en revenant.
const FILE: usize = 64;
/// Pages ouvertes au plus par compte : la plus ancienne est coupée.
const PAGES: usize = 8;
/// Un « écrit… » au plus par page dans ce délai.
const ECRIT_PAUSE: Duration = Duration::from_secs(2);
/// La page n'envoie que « écrit… ».
pub const MESSAGE_MAX: usize = 1024;

/// Ce qui a ouvert le canal, revérifié à chaque signe de vie.
pub enum Preuve {
    /// Session du site.
    Session(Id),
    /// Téléphone connecté (`app_autorisations`) : le canal vit plus longtemps
    /// que le jeton d'accès qui l'a ouvert.
    App(i64),
}

impl Preuve {
    pub async fn valable(&self, state: &AppState, user: i64) -> bool {
        // École fermée, messagerie éteinte ou compte suspendu : même refus
        // que pour une page.
        if super::moi(state, user).await.is_err() {
            return false;
        }
        match self {
            Self::Session(id) => crate::auth::session::vaut_encore(state, Some(*id), user).await,
            Self::App(autorisation) => {
                state.config.app_ios
                    && matches!(
                        crate::appli::jetons::valable(state, *autorisation, user).await,
                        Ok(Some(_))
                    )
            }
        }
    }
}

type Page = (u64, mpsc::Sender<Utf8Bytes>);

/// Les pages ouvertes de chaque compte (dans `AppState`).
pub struct Live {
    /// Modifications, réactions et renommages par compte : 60 d'un coup, puis
    /// un par seconde.
    pub debit: DefaultKeyedRateLimiter<i64>,
    /// Prévenir quelqu'un qui a coupé la conversation, par (auteur, destinataire) :
    /// 3 d'un coup, puis une par 10 minutes. En mémoire : remis à zéro au redémarrage.
    pub mentions: DefaultKeyedRateLimiter<(i64, i64)>,
    comptes: Mutex<HashMap<i64, Vec<Page>>>,
    suivant: AtomicU64,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            debit: DefaultKeyedRateLimiter::keyed(quota(60, Duration::from_secs(1))),
            mentions: DefaultKeyedRateLimiter::keyed(quota(3, Duration::from_secs(600))),
            comptes: Mutex::default(),
            suivant: AtomicU64::default(),
        }
    }
}

impl Live {
    fn comptes(&self) -> MutexGuard<'_, HashMap<i64, Vec<Page>>> {
        // Un verrou empoisonné garde des données cohérentes : sections
        // courtes, sans `await`.
        self.comptes.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn entrer(&self, user: i64) -> (u64, mpsc::Receiver<Utf8Bytes>) {
        let (tx, rx) = mpsc::channel(FILE);
        let id = self.suivant.fetch_add(1, Ordering::Relaxed);
        let mut comptes = self.comptes();
        let pages = comptes.entry(user).or_default();
        if pages.len() >= PAGES {
            pages.remove(0);
        }
        pages.push((id, tx));
        (id, rx)
    }

    fn sortir(&self, user: i64, id: u64) {
        let mut comptes = self.comptes();
        if let Some(pages) = comptes.get_mut(&user) {
            pages.retain(|p| p.0 != id);
            if pages.is_empty() {
                comptes.remove(&user);
            }
        }
    }

    /// Envoie à toutes les pages d'un compte. Une file pleine coupe la page.
    pub fn envoyer(&self, user: i64, message: &Value) {
        if let Some(pages) = self.comptes().get_mut(&user) {
            let texte = Utf8Bytes::from(message.to_string());
            pages.retain(|p| p.1.try_send(texte.clone()).is_ok());
        }
    }

    /// Comptes connectés (pour les tests).
    pub fn connectes(&self) -> usize {
        self.comptes().len()
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Recu {
    Typing { conversation: i64 },
}

fn texte(message: &Value) -> Message {
    Message::Text(Utf8Bytes::from(message.to_string()))
}

/// La vie d'une page connectée.
pub async fn suivre(mut socket: WebSocket, state: AppState, user: i64, preuve: Preuve) {
    let (page, mut rx) = state.messages.entrer(user);
    if socket
        .send(texte(&json!({ "type": "ready" })))
        .await
        .is_ok()
    {
        let mut signe = tokio::time::interval(SIGNE_DE_VIE);
        signe.tick().await;
        let mut dernier_ecrit: Option<Instant> = None;
        loop {
            tokio::select! {
                recu = socket.recv() => match recu {
                    Some(Ok(Message::Text(corps))) => {
                        let Ok(Recu::Typing { conversation }) = serde_json::from_str(corps.as_str()) else {
                            continue;
                        };
                        if dernier_ecrit.is_some_and(|t| t.elapsed() < ECRIT_PAUSE) {
                            continue;
                        }
                        dernier_ecrit = Some(Instant::now());
                        // Une conversation étrangère ou bloquée : rien, sans le dire.
                        let _ = super::ecrit(&state, user, conversation).await;
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => {}
                },
                envoi = rx.recv() => {
                    // `None` : page coupée (file pleine, trop de pages).
                    let Some(corps) = envoi else { break };
                    if socket.send(Message::Text(corps)).await.is_err() {
                        break;
                    }
                }
                _ = signe.tick() => {
                    if !preuve.valable(&state, user).await {
                        let _ = socket.send(texte(&json!({ "type": "gone" }))).await;
                        break;
                    }
                    if socket.send(Message::Ping(Default::default())).await.is_err() {
                        break;
                    }
                }
            }
        }
    }
    state.messages.sortir(user, page);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_page_qui_ne_lit_plus_est_coupee_les_autres_restent() {
        let live = Live::default();
        let (_, mut lente) = live.entrer(1);
        for n in 0..=FILE {
            live.envoyer(1, &json!(n));
        }
        assert_eq!(live.comptes()[&1].len(), 0);
        let (id, mut vive) = live.entrer(1);
        live.envoyer(1, &json!("a"));
        live.envoyer(2, &json!("pour un autre"));
        assert_eq!(vive.try_recv().unwrap().as_str(), "\"a\"");
        assert!(vive.try_recv().is_err());
        assert_eq!(lente.try_recv().unwrap().as_str(), "0");
        live.sortir(1, id);
        assert_eq!(live.connectes(), 0);
    }

    #[test]
    fn la_neuvieme_page_coupe_la_plus_ancienne() {
        let live = Live::default();
        let pages: Vec<_> = (0..=PAGES).map(|_| live.entrer(1)).collect();
        let restantes = live.comptes()[&1].iter().map(|p| p.0).collect::<Vec<_>>();
        assert_eq!(restantes.len(), PAGES);
        assert!(!restantes.contains(&pages[0].0));
    }
}
