//! Courrier : l'envoi des courriels de dashu par un relais SMTP (Brevo, en
//! pratique), et les jetons que portent leurs liens.
//!
//! * [`Courrier`] envoie un message : plafonds (250 par 24 heures glissantes
//!   en tout dont les deux cinquièmes (100) ne servent qu'aux inscriptions
//!   ([`Rang`]), par adresse 1 par 10 minutes et 3 par 24 heures, comptés en
//!   base), trois essais espacés pour un échec temporaire, arrêt de tout
//!   l'envoi quand le relais rejette la clé SMTP ou dit son quota atteint.
//! * [`jetons`] : la table `email_tokens` (créer, vérifier sans consommer,
//!   consommer une fois, purger).
//! * [`gabarits`] : les messages, en texte brut et en HTML simple.
//!
//! Aucune route ici : les pages qui s'en servent (`/rejoindre`…) sont dans
//! `crate::rejoindre`. Le jeton en clair n'existe que dans le lien du message, en mémoire
//! le temps de l'envoi : ni la base ni les journaux ne le voient, et les
//! journaux ne portent jamais une adresse, ni son empreinte.

pub mod gabarits;
pub mod jetons;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::Context as _;
use lettre::message::{Mailbox, MultiPart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use sqlx::SqlitePool;

use crate::config::SmtpConfig;

/// Délai d'une conversation avec le relais.
const DELAI_RELAIS: Duration = Duration::from_secs(20);
const JOUR: i64 = 24 * 3600;
/// Une même adresse ne reçoit pas deux courriels à moins de 10 minutes…
const ENTRE_DEUX: i64 = 600;
/// … ni plus de trois par 24 heures.
const PAR_ADRESSE_ET_JOUR: i64 = 3;

/// L'adresse d'aide de Survol : celle où tombent les réponses à chaque courriel
/// (`Reply-To`) et celle que les messages donnent pour une question.
pub const SUPPORT: &str = "support@survol.dev";

/// Un message prêt à partir.
pub struct Rendu {
    pub objet: String,
    pub texte: String,
    pub html: String,
}

/// Ce qu'un courriel est devant le plafond du jour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rang {
    /// Sans lui, une personne ne peut pas créer son compte (le lien de
    /// vérification d'une inscription) : il va jusqu'au plafond entier.
    Inscription,
    /// Mot de passe oublié, annonce : il s'arrête quand il ne reste que la
    /// part gardée aux inscriptions.
    Autre,
    /// Inviter quelqu'un : il s'arrête plus tôt, avec les annonces, pour
    /// laisser une part aux mots de passe oubliés.
    Invitation,
}

/// Le plafond qui a refusé un envoi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plafond {
    /// Le total par 24 heures glissantes (`SMTP_MAX_PER_DAY`).
    Jour,
    /// Le total sans la part gardée aux courriels qui passent avant celui-ci :
    /// ne refuse jamais une inscription.
    Reserve,
    /// Cette adresse a déjà reçu un courriel il y a moins de 10 minutes.
    AdresseDixMinutes,
    /// Cette adresse en a déjà reçu trois en 24 heures.
    AdresseJour,
}

/// Pourquoi un courriel n'est pas parti.
#[derive(Debug)]
pub enum Echec {
    /// Pas de `SMTP_HOST` : rien ne part.
    NonConfigure,
    /// Adresse refusée avant tout envoi (forme invalide).
    Invalide,
    Plafond(Plafond),
    /// Le lien d'école a atteint son plafond de demandes (par heure ou par
    /// jour) : décidé dans la requête qui crée le jeton.
    PlafondLien,
    /// Tout l'envoi est arrêté (clé SMTP rejetée, quota du relais atteint)
    /// jusqu'au prochain démarrage de dashu. Le texte est un code court.
    Arrete(String),
    /// Le relais refuse cette adresse (5xx) : inutile de réessayer.
    Refuse(String),
    /// Le relais n'a pas répondu comme il faut après tous les essais.
    Temporaire(String),
    Base(sqlx::Error),
}

impl Echec {
    /// Un code court, sans adresse, pour `email_tokens.send_error`.
    pub fn code(&self) -> String {
        match self {
            Echec::NonConfigure => "non-configure".into(),
            Echec::Invalide => "adresse-invalide".into(),
            Echec::Plafond(Plafond::Jour) => "plafond-jour".into(),
            Echec::Plafond(Plafond::Reserve) => "plafond-reserve".into(),
            Echec::Plafond(Plafond::AdresseDixMinutes) => "plafond-10-min".into(),
            Echec::Plafond(Plafond::AdresseJour) => "plafond-adresse".into(),
            Echec::PlafondLien => "plafond-lien".into(),
            Echec::Arrete(code) => format!("arrete-{code}"),
            Echec::Refuse(code) => format!("refuse-{code}"),
            Echec::Temporaire(code) => format!("temporaire-{code}"),
            Echec::Base(_) => "base".into(),
        }
    }
}

impl std::fmt::Display for Echec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Echec::NonConfigure => f.write_str("courrier non configuré : SMTP_HOST manque"),
            Echec::Invalide => f.write_str("adresse e-mail invalide"),
            Echec::Plafond(Plafond::Jour) => {
                f.write_str("trop de courriels aujourd'hui : plafond du jour atteint")
            }
            Echec::Plafond(Plafond::Reserve) => f.write_str(
                "trop de courriels aujourd'hui : le reste est gardé à ceux qui passent avant",
            ),
            Echec::Plafond(Plafond::AdresseDixMinutes) => {
                f.write_str("un courriel vient déjà d'être envoyé à cette adresse")
            }
            Echec::Plafond(Plafond::AdresseJour) => {
                f.write_str("trop de courriels pour cette adresse aujourd'hui")
            }
            Echec::PlafondLien => f.write_str("plafond de demandes du lien d'école atteint"),
            Echec::Arrete(code) => write!(
                f,
                "envoi arrêté ({code}) : redémarrer dashu après correction"
            ),
            Echec::Refuse(code) => write!(f, "adresse refusée par le relais ({code})"),
            Echec::Temporaire(code) => write!(f, "relais injoignable ou occupé ({code})"),
            Echec::Base(error) => write!(f, "base de données : {error}"),
        }
    }
}

impl std::error::Error for Echec {}

impl From<sqlx::Error> for Echec {
    fn from(error: sqlx::Error) -> Self {
        Echec::Base(error)
    }
}

struct Reglages {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
    hote: String,
    max_par_jour: u32,
    pauses: Vec<Duration>,
}

impl Reglages {
    /// Combien d'envois des 24 dernières heures laissent encore passer ce
    /// rang. La part gardée aux inscriptions est de deux cinquièmes du
    /// plafond (100 sur 250) : toujours moins que le plafond, donc un petit
    /// plafond laisse au moins une place aux autres.
    fn limite(&self, rang: Rang) -> i64 {
        let max = i64::from(self.max_par_jour);
        match rang {
            Rang::Inscription => max,
            Rang::Autre => max - max * 2 / 5,
            Rang::Invitation => self.limite_en_nombre(),
        }
    }

    /// Où s'arrêtent une annonce à tous et les invitations : un cinquième du
    /// plafond avant la limite des autres courriels (100 sur 250), pour ne pas
    /// prendre toute leur part. Au moins un par 24 heures, quel que soit le plafond.
    fn limite_en_nombre(&self) -> i64 {
        self.limite(Rang::Autre) - i64::from(self.max_par_jour) / 5
    }
}

/// L'envoi de courriels. Sans `SMTP_HOST` il existe quand même : chaque envoi
/// répond [`Echec::NonConfigure`].
pub struct Courrier {
    reglages: Option<Reglages>,
    /// Le code qui a arrêté tout l'envoi, s'il y en a un (une seule alerte).
    arret: Mutex<Option<String>>,
    /// Vrai tant que le plafond du jour a déjà été signalé (une seule alerte).
    plafond_signale: AtomicBool,
    /// Pareil pour la part gardée aux inscriptions.
    reserve_signalee: AtomicBool,
}

impl Courrier {
    /// Prépare le transport : l'expéditeur et l'hôte invalides échouent ici,
    /// au démarrage. STARTTLS est obligatoire (`sans_tls` ne sert qu'aux tests).
    pub fn new(config: Option<&SmtpConfig>) -> anyhow::Result<Self> {
        let reglages = match config {
            None => None,
            Some(smtp) => {
                let from: Mailbox = smtp
                    .from
                    .parse()
                    .context("SMTP_FROM invalide (attendu : Nom <adresse@ton-domaine>)")?;
                let builder = if smtp.sans_tls {
                    AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(smtp.host.as_str())
                } else {
                    AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&smtp.host)
                        .context("SMTP_HOST invalide")?
                };
                let transport = builder
                    .port(smtp.port)
                    .credentials(Credentials::new(smtp.user.clone(), smtp.password.clone()))
                    .timeout(Some(DELAI_RELAIS))
                    .build();
                Some(Reglages {
                    transport,
                    from,
                    hote: smtp.host.clone(),
                    max_par_jour: smtp.max_per_day,
                    pauses: smtp.pauses.clone(),
                })
            }
        };
        Ok(Self {
            reglages,
            arret: Mutex::new(None),
            plafond_signale: AtomicBool::new(false),
            reserve_signalee: AtomicBool::new(false),
        })
    }

    /// Vrai si un relais est réglé : les pages qui envoient s'effacent sinon.
    pub fn configure(&self) -> bool {
        self.reglages.is_some()
    }

    /// Le code qui a arrêté tout l'envoi, s'il y en a un.
    pub fn arret(&self) -> Option<String> {
        self.arret.lock().unwrap().clone()
    }

    /// Arrête tout l'envoi, avec une seule alerte (journal d'erreur).
    fn arreter(&self, code: &str, hote: &str) {
        let mut arret = self.arret.lock().unwrap();
        if arret.is_none() {
            *arret = Some(code.to_string());
            tracing::error!(
                code,
                hote,
                "courrier : envoi arrêté pour tous, redémarrer dashu après correction"
            );
        }
    }

    /// Reste-t-il de la place pour un envoi en nombre (`annonces`) ? Il
    /// s'arrête avant les courriels [`Rang::Autre`] (100 sur 250, contre 150
    /// pour eux) : le reste est gardé aux inscriptions et aux mots de passe
    /// oubliés.
    pub async fn place_en_nombre(&self, db: &SqlitePool, now: i64) -> sqlx::Result<bool> {
        let limite = self.reglages.as_ref().map_or(0, |r| r.limite_en_nombre());
        let envoyes: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM courrier_envois WHERE envoye_le > ?")
                .bind(now - JOUR)
                .fetch_one(db)
                .await?;
        Ok(envoyes < limite)
    }

    /// Prend une place dans les plafonds (une ligne de `courrier_envois`,
    /// écrite en une seule requête : deux envois simultanés ne dépassent
    /// pas, ni le plafond entier ni celui des courriels qui ne sont pas des
    /// inscriptions).
    pub async fn reserver(
        &self,
        db: &SqlitePool,
        now: i64,
        a: &str,
        rang: Rang,
    ) -> Result<(), Echec> {
        let reglages = self.reglages.as_ref().ok_or(Echec::NonConfigure)?;
        if let Some(code) = self.arret() {
            return Err(Echec::Arrete(code));
        }
        let adresse = empreinte(a);
        let pris = sqlx::query(
            "INSERT INTO courrier_envois (envoye_le, destinataire)
             SELECT ?1, ?2
              WHERE (SELECT COUNT(*) FROM courrier_envois WHERE envoye_le > ?1 - ?3) < ?4
                AND (SELECT COUNT(*) FROM courrier_envois
                      WHERE destinataire = ?2 AND envoye_le > ?1 - ?3) < ?5
                AND NOT EXISTS (SELECT 1 FROM courrier_envois
                                 WHERE destinataire = ?2 AND envoye_le > ?1 - ?6)",
        )
        .bind(now)
        .bind(&adresse)
        .bind(JOUR)
        .bind(reglages.limite(rang))
        .bind(PAR_ADRESSE_ET_JOUR)
        .bind(ENTRE_DEUX)
        .execute(db)
        .await?
        .rows_affected();
        if pris == 1 {
            self.plafond_signale.store(false, Ordering::Relaxed);
            if rang == Rang::Autre {
                self.reserve_signalee.store(false, Ordering::Relaxed);
            }
            return Ok(());
        }
        let (jour, dix_minutes): (i64, i64) = sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM courrier_envois WHERE envoye_le > ?1 - ?3),
                    (SELECT COUNT(*) FROM courrier_envois
                      WHERE destinataire = ?2 AND envoye_le > ?1 - ?4)",
        )
        .bind(now)
        .bind(&adresse)
        .bind(JOUR)
        .bind(ENTRE_DEUX)
        .fetch_one(db)
        .await?;
        let plafond = if jour >= i64::from(reglages.max_par_jour) {
            if !self.plafond_signale.swap(true, Ordering::Relaxed) {
                tracing::error!(
                    max = reglages.max_par_jour,
                    "courrier : plafond du jour atteint, plus aucun envoi avant qu'une place se libère"
                );
            }
            Plafond::Jour
        } else if jour >= reglages.limite(rang) {
            // Une invitation refusée a déjà sa ligne au journal (`parrainage`).
            if rang == Rang::Autre && !self.reserve_signalee.swap(true, Ordering::Relaxed) {
                tracing::error!(
                    max = reglages.max_par_jour,
                    "courrier : la part gardée aux inscriptions est atteinte, les autres courriels sont refusés avant qu'une place se libère"
                );
            }
            Plafond::Reserve
        } else if dix_minutes > 0 {
            Plafond::AdresseDixMinutes
        } else {
            Plafond::AdresseJour
        };
        Err(Echec::Plafond(plafond))
    }

    /// Rend la place prise par [`Self::reserver`] quand rien n'est parti (la
    /// demande est refusée plus loin) : sinon une rafale vide le plafond du jour.
    pub async fn rendre(&self, db: &SqlitePool, now: i64, a: &str) -> sqlx::Result<()> {
        sqlx::query(
            "DELETE FROM courrier_envois WHERE rowid =
               (SELECT rowid FROM courrier_envois WHERE destinataire = ? AND envoye_le = ? LIMIT 1)",
        )
        .bind(empreinte(a))
        .bind(now)
        .execute(db)
        .await?;
        Ok(())
    }

    /// Envoie le message (plafonds compris). Rend `Ok` quand le relais l'a
    /// accepté.
    pub async fn envoyer(
        &self,
        db: &SqlitePool,
        now: i64,
        a: &str,
        rang: Rang,
        rendu: Rendu,
    ) -> Result<(), Echec> {
        self.reserver(db, now, a, rang).await?;
        self.transmettre(a, rendu).await.1
    }

    /// Remet le message au relais, après [`Courrier::reserver`]. Un échec
    /// temporaire (connexion, délai, 4xx) est réessayé après chaque pause de
    /// la configuration (trois essais par défaut) ; un 5xx d'authentification
    /// ou de quota arrête tout l'envoi ; un autre 5xx ne vaut que pour cette
    /// adresse. Rend le nombre d'essais et le résultat.
    ///
    /// raccourci : lettre ne dit pas quelle commande a reçu le 5xx. Un refus
    /// de l'expéditeur (`MAIL FROM`) est donc compté comme celui d'une
    /// adresse ; il se voit au journal (code, jamais l'adresse). À reprendre
    /// si le relais en donne un jour.
    pub async fn transmettre(&self, a: &str, rendu: Rendu) -> (u8, Result<(), Echec>) {
        let Some(reglages) = self.reglages.as_ref() else {
            return (0, Err(Echec::NonConfigure));
        };
        let Ok(to) = a.parse::<lettre::Address>() else {
            return (0, Err(Echec::Invalide));
        };
        let mut essais = 0u8;
        loop {
            if let Some(code) = self.arret() {
                return (essais, Err(Echec::Arrete(code)));
            }
            essais += 1;
            let message = Message::builder()
                .from(reglages.from.clone())
                .reply_to(Mailbox::new(None, SUPPORT.parse().expect("SUPPORT")))
                .to(Mailbox::new(None, to.clone()))
                .subject(rendu.objet.clone())
                .multipart(MultiPart::alternative_plain_html(
                    rendu.texte.clone(),
                    rendu.html.clone(),
                ));
            let Ok(message) = message else {
                return (essais, Err(Echec::Invalide));
            };
            let Err(error) = reglages.transport.send(message).await else {
                return (essais, Ok(()));
            };
            let code = error
                .status()
                .map_or_else(|| "reseau".to_string(), |code| code.to_string());
            // Le texte du relais peut citer l'adresse : on n'en garde que le code.
            tracing::warn!(code, hote = %reglages.hote, essai = essais, "courrier : échec d'envoi");
            if error.is_permanent() {
                let quota = error.to_string().to_lowercase().contains("quota");
                if matches!(code.as_str(), "530" | "534" | "535" | "538") || quota {
                    self.arreter(&code, &reglages.hote);
                    return (essais, Err(Echec::Arrete(code)));
                }
                return (essais, Err(Echec::Refuse(code)));
            }
            match reglages.pauses.get(usize::from(essais) - 1) {
                Some(pause) => tokio::time::sleep(*pause).await,
                None => return (essais, Err(Echec::Temporaire(code))),
            }
        }
    }
}

/// Empreinte d'une adresse (minuscules) : ce que gardent les plafonds et les
/// journaux à sa place.
fn empreinte(adresse: &str) -> String {
    crate::auth::tokens::hash(&adresse.trim().to_lowercase())
}

/// Crée le jeton de vérification d'une inscription et envoie le courriel qui
/// porte son lien (24 heures). L'ordre compte : les plafonds d'abord, pour
/// qu'une demande refusée ne laisse aucun jeton ; le résultat de l'envoi est
/// ensuite noté sur la ligne du jeton (`sent_at` ou `send_error`).
pub async fn envoyer_verification(
    courrier: &Courrier,
    db: &SqlitePool,
    base_url: &str,
    now: i64,
    email: &str,
    ecole: Option<&str>,
    origine: Option<jetons::Origine>,
) -> Result<(), Echec> {
    if !crate::instance::valid_email(email) {
        return Err(Echec::Invalide);
    }
    courrier.reserver(db, now, email, Rang::Inscription).await?;
    let genre = jetons::Genre::InscriptionOrg;
    let clair = match jetons::creer(db, genre, email, None, origine, now).await {
        Ok(clair) => clair,
        Err(echec) => {
            courrier.rendre(db, now, email).await?;
            return Err(echec);
        }
    };
    let lien = format!("{base_url}/inscription/confirmer?t={clair}");
    let rendu = gabarits::verification(base_url, ecole, &lien, now + genre.duree());
    let (essais, resultat) = courrier.transmettre(email, rendu).await;
    jetons::marquer_envoi(db, &clair, now, essais, resultat.as_ref().err()).await?;
    resultat
}

/// Crée le jeton « mot de passe oublié » d'un compte et envoie le courriel
/// qui porte son lien (1 heure). Mêmes plafonds d'envoi que la vérification,
/// mais [`Rang::Autre`] : il ne touche pas à la part des inscriptions.
pub async fn envoyer_reinit(
    courrier: &Courrier,
    db: &SqlitePool,
    base_url: &str,
    now: i64,
    email: &str,
    user_id: i64,
) -> Result<(), Echec> {
    if !crate::instance::valid_email(email) {
        return Err(Echec::Invalide);
    }
    courrier.reserver(db, now, email, Rang::Autre).await?;
    let genre = jetons::Genre::Reinit;
    let clair = jetons::creer(db, genre, email, Some(user_id), None, now).await?;
    let lien = format!("{base_url}/mot-de-passe/nouveau?t={clair}");
    let rendu = gabarits::reinit(base_url, &lien, now + genre.duree());
    let (essais, resultat) = courrier.transmettre(email, rendu).await;
    jetons::marquer_envoi(db, &clair, now, essais, resultat.as_ref().err()).await?;
    resultat
}
