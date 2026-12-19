//! Faux serveur SMTP des tests du courrier : il écoute en local, garde les
//! messages reçus et répond 250 (ou le code qu'on lui impose : 421, 550,
//! 535…). Pas de TLS : la configuration de test pose `sans_tls`.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use base64::Engine as _;
use dashu::config::SmtpConfig;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

/// Un message reçu, tel que le serveur l'a lu.
#[derive(Clone, Default)]
pub struct Recu {
    pub de: String,
    pub a: Vec<String>,
    /// Tout ce qui suit `DATA` (en-têtes et corps), sans le point final.
    pub donnees: String,
}

/// Les réponses imposées : une ligne complète, par exemple `550 boite inconnue`.
/// Vide : le serveur répond 250.
#[derive(Default)]
pub struct Etat {
    pub messages: Vec<Recu>,
    /// Connexions acceptées (un essai d'envoi = une connexion).
    pub connexions: u32,
    pub salutation: Option<String>,
    pub auth: Option<String>,
    pub mail: Option<String>,
    /// Par adresse (minuscules).
    pub rcpt: HashMap<String, String>,
    pub rcpt_tous: Option<String>,
    /// `rcpt_tous` ne vaut que pour les N premiers `RCPT` (0 : toujours).
    pub rcpt_tous_fois: u32,
    pub data: Option<String>,
}

pub struct FauxSmtp {
    pub addr: SocketAddr,
    etat: Arc<Mutex<Etat>>,
}

impl FauxSmtp {
    pub async fn demarrer() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let etat = Arc::new(Mutex::new(Etat::default()));
        let garde = etat.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                garde.lock().unwrap().connexions += 1;
                tokio::spawn(session(socket, garde.clone()));
            }
        });
        Self { addr, etat }
    }

    pub fn etat(&self) -> MutexGuard<'_, Etat> {
        self.etat.lock().unwrap()
    }

    pub fn messages(&self) -> Vec<Recu> {
        self.etat().messages.clone()
    }

    /// La configuration d'un dashu qui envoie ici : sans TLS, sans pause entre
    /// les essais, plafond de 250.
    pub fn config(&self) -> SmtpConfig {
        SmtpConfig {
            host: "127.0.0.1".into(),
            port: self.addr.port(),
            user: "utilisateur-de-test".into(),
            password: "mot-de-passe-de-test".into(),
            from: "dashu <ne-pas-repondre@dashu.test>".into(),
            max_per_day: 250,
            pauses: vec![Duration::ZERO; 2],
            sans_tls: true,
        }
    }
}

/// La réponse imposée, ou celle par défaut.
fn reponse(imposee: &Option<String>, defaut: &str) -> String {
    format!("{}\r\n", imposee.as_deref().unwrap_or(defaut))
}

fn entre_chevrons(ligne: &str) -> String {
    let debut = ligne.find('<').map_or(0, |i| i + 1);
    let fin = ligne.rfind('>').unwrap_or(ligne.len());
    ligne[debut..fin].trim().to_lowercase()
}

async fn session(socket: TcpStream, etat: Arc<Mutex<Etat>>) {
    let (lecture, mut ecriture) = socket.into_split();
    let mut lecture = BufReader::new(lecture);
    let salut = reponse(&etat.lock().unwrap().salutation, "220 faux serveur SMTP");
    if ecriture.write_all(salut.as_bytes()).await.is_err() || salut.starts_with('4') {
        return;
    }
    let mut courant = Recu::default();
    let mut ligne = String::new();
    loop {
        ligne.clear();
        if lecture.read_line(&mut ligne).await.unwrap_or(0) == 0 {
            return;
        }
        let commande = ligne.trim_end().to_uppercase();
        let sortie = if commande.starts_with("EHLO") || commande.starts_with("HELO") {
            "250-faux serveur\r\n250 AUTH PLAIN\r\n".to_string()
        } else if commande == "AUTH PLAIN" {
            // Sans réponse initiale : on la demande, puis on répond.
            ecriture.write_all(b"334 \r\n").await.ok();
            ligne.clear();
            lecture.read_line(&mut ligne).await.ok();
            reponse(&etat.lock().unwrap().auth, "235 ok")
        } else if commande.starts_with("AUTH") {
            reponse(&etat.lock().unwrap().auth, "235 ok")
        } else if commande.starts_with("MAIL FROM") {
            courant = Recu {
                de: entre_chevrons(&ligne),
                ..Recu::default()
            };
            reponse(&etat.lock().unwrap().mail, "250 ok")
        } else if commande.starts_with("RCPT TO") {
            let adresse = entre_chevrons(&ligne);
            let mut e = etat.lock().unwrap();
            let mut r = e.rcpt.get(&adresse).cloned();
            if r.is_none() && e.rcpt_tous.is_some() {
                r = e.rcpt_tous.clone();
                if e.rcpt_tous_fois == 1 {
                    e.rcpt_tous = None;
                }
                e.rcpt_tous_fois = e.rcpt_tous_fois.saturating_sub(1);
            }
            if r.as_ref().is_none_or(|r| r.starts_with('2')) {
                courant.a.push(adresse);
            }
            reponse(&r, "250 ok")
        } else if commande == "DATA" {
            ecriture.write_all(b"354 envoie\r\n").await.ok();
            let mut donnees = String::new();
            loop {
                ligne.clear();
                if lecture.read_line(&mut ligne).await.unwrap_or(0) == 0 {
                    return;
                }
                if ligne == ".\r\n" {
                    break;
                }
                // Un point en tête de ligne est doublé à l'envoi.
                donnees += ligne.strip_prefix('.').unwrap_or(&ligne);
            }
            let mut e = etat.lock().unwrap();
            if e.data.is_none() {
                courant.donnees = donnees;
                e.messages.push(std::mem::take(&mut courant));
            }
            reponse(&e.data, "250 ok")
        } else if commande == "QUIT" {
            ecriture.write_all(b"221 au revoir\r\n").await.ok();
            return;
        } else {
            "250 ok\r\n".to_string()
        };
        if ecriture.write_all(sortie.as_bytes()).await.is_err() {
            return;
        }
    }
}

impl Recu {
    /// La valeur d'un en-tête du message (les lignes repliées recollées).
    pub fn entete(&self, nom: &str) -> Option<String> {
        let (tete, _) = self.donnees.split_once("\r\n\r\n")?;
        let prefixe = format!("{}:", nom.to_lowercase());
        let mut valeur: Option<String> = None;
        for ligne in tete.split("\r\n") {
            if let Some(v) = valeur.as_mut() {
                if ligne.starts_with([' ', '\t']) {
                    v.push_str(ligne);
                    continue;
                }
                break;
            }
            if ligne.to_lowercase().starts_with(&prefixe) {
                valeur = Some(ligne[prefixe.len()..].trim().to_string());
            }
        }
        valeur
    }

    /// Les noms de tous les en-têtes du message, en minuscules.
    pub fn noms_d_entetes(&self) -> Vec<String> {
        let tete = self.donnees.split_once("\r\n\r\n").map_or("", |(t, _)| t);
        tete.split("\r\n")
            .filter(|l| !l.starts_with([' ', '\t']))
            .filter_map(|l| l.split_once(':'))
            .map(|(nom, _)| nom.to_lowercase())
            .collect()
    }

    /// L'objet décodé (mots encodés `=?utf-8?b?…?=` ou `?q?`).
    pub fn objet(&self) -> String {
        let brut = self.entete("subject").unwrap_or_default();
        let mut objet = String::new();
        let mut precedent_encode = false;
        for mot in brut.split(' ').filter(|mot| !mot.is_empty()) {
            let encode = mot.starts_with("=?") && mot.ends_with("?=");
            // Entre deux mots encodés, l'espace n'existe pas.
            if !objet.is_empty() && !(encode && precedent_encode) {
                objet.push(' ');
            }
            objet.push_str(&if encode {
                decoder_mot(mot)
            } else {
                mot.to_string()
            });
            precedent_encode = encode;
        }
        objet
    }

    /// Le texte brut et le HTML décodés (encodage de transfert compris), l'un
    /// derrière l'autre.
    pub fn corps(&self) -> String {
        let Some((tete, corps)) = self.donnees.split_once("\r\n\r\n") else {
            return String::new();
        };
        let Some(debut) = tete.find("boundary=\"") else {
            return decoder_partie(tete, corps);
        };
        let borne = &tete[debut + 10..];
        let borne = format!("--{}", &borne[..borne.find('"').unwrap()]);
        corps
            .split(&borne)
            .filter_map(|partie| partie.trim_start_matches("\r\n").split_once("\r\n\r\n"))
            .map(|(t, c)| decoder_partie(t, c))
            .collect::<Vec<_>>()
            .join("\n----\n")
    }
}

fn decoder_mot(mot: &str) -> String {
    let interne = mot
        .strip_prefix("=?")
        .and_then(|m| m.strip_suffix("?="))
        .unwrap();
    let mut morceaux = interne.splitn(3, '?');
    let (_charset, encodage, texte) = (morceaux.next(), morceaux.next(), morceaux.next());
    match (encodage.map(str::to_lowercase).as_deref(), texte) {
        (Some("b"), Some(t)) => {
            let octets = base64::engine::general_purpose::STANDARD.decode(t).unwrap();
            String::from_utf8(octets).unwrap()
        }
        (Some("q"), Some(t)) => String::from_utf8(quoted_printable(&t.replace('_', " "))).unwrap(),
        _ => mot.to_string(),
    }
}

fn decoder_partie(tete: &str, corps: &str) -> String {
    let encodage = tete
        .to_lowercase()
        .lines()
        .find_map(|l| {
            l.strip_prefix("content-transfer-encoding:")
                .map(|v| v.trim().to_string())
        })
        .unwrap_or_default();
    let octets = match encodage.as_str() {
        "base64" => {
            let propre: String = corps.chars().filter(|c| !c.is_whitespace()).collect();
            base64::engine::general_purpose::STANDARD
                .decode(propre)
                .unwrap_or_default()
        }
        "quoted-printable" => quoted_printable(corps),
        _ => corps.as_bytes().to_vec(),
    };
    String::from_utf8_lossy(&octets).into_owned()
}

fn quoted_printable(texte: &str) -> Vec<u8> {
    let octets = texte.as_bytes();
    let mut sortie = Vec::new();
    let mut i = 0;
    while i < octets.len() {
        if octets[i] == b'=' {
            if octets[i + 1..].starts_with(b"\r\n") {
                i += 3;
                continue;
            }
            if let Some(hex) = texte.get(i + 1..i + 3)
                && let Ok(octet) = u8::from_str_radix(hex, 16)
            {
                sortie.push(octet);
                i += 3;
                continue;
            }
        }
        sortie.push(octets[i]);
        i += 1;
    }
    sortie
}
