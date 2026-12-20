//! Validation des mises à jour sur l'iPhone (SPEC, « dashu — Validation des
//! mises à jour sur l'iPhone »).
//!
//! **dashu relaie seulement.** L'agent de l'hôte (`dashu-valideur`) dépose une
//! demande par `dashu-validation deposer` ; dashu la range telle quelle, la
//! rend à la page de validation (`https://valider.dashu.dev`), garde la
//! réponse de la page pour l'agent, et envoie les notifications. Il ne crée
//! jamais une demande, n'en modifie jamais les octets, ne détient aucune clé
//! et ne vérifie aucune signature : c'est l'hôte qui vérifie. Un dashu
//! compromis peut bloquer ou envoyer un faux Non, jamais faire exécuter
//! quelque chose.
//!
//! * [`cli`] : `dashu validation deposer|lire|resultat|annuler`, appelé par
//!   `/usr/local/sbin/dashu-validation` (deploy/lxc), en root, par l'hôte.
//! * [`routes`] : les deux routes publiques `GET` et `POST /validation/<id>`.
//! * ici : le rangement (table `validations`), la saisie stricte de ce qui
//!   vient de l'hôte, et les notifications ([`remind`], dans la boucle des
//!   rappels de `push`).

pub mod cli;
pub mod routes;

use anyhow::{Context as _, bail, ensure};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::AppState;
use crate::push::{self, Payload};

/// La seule autre origine que le service worker ouvre (src/push/sw.js) et la
/// seule qui lit les routes publiques (CORS).
pub const ORIGIN: &str = "https://valider.dashu.dev";
/// Octets déposés, réponse de la page, texte du résultat : plafonds.
pub const MAX_OCTETS: usize = 16 * 1024;
/// Une demande `social` porte l'image à publier (JPEG de 4 Mo au plus, en
/// base64) et la photo de profil : la page la montre telle quelle.
pub const MAX_OCTETS_SOCIAL: usize = 6 * 1024 * 1024;
pub const MAX_REPONSE: usize = 8 * 1024;
pub const MAX_RESULTAT: usize = 2 * 1024;
/// Validité d'une demande : 12 h (SPEC) ; 24 h au plus acceptées au dépôt.
const MAX_VALIDITE: i64 = 24 * 3600;
/// Les lignes plus vieilles sont effacées.
const GARDE: i64 = 30 * 24 * 3600;
/// Un résultat non notifié (aucun appareil) est encore tenté 24 h après
/// l'expiration de la demande.
const GRACE_RESULTAT: i64 = 24 * 3600;
/// Une demande qui n'a toujours pas de réponse est renvoyée deux fois : 30
/// minutes, puis 2 heures après sa première notification (jamais au-delà de
/// sa validité). Un appareil « mort » (icône retirée de l'écran d'accueil)
/// peut accepter l'envoi sans rien afficher : sans rappel, la demande
/// expirait sans que personne la voie. Un rappel n'est pas une demande de
/// plus : le plafond de 10 par 24 heures, c'est celui de l'hôte, à la création.
const RAPPELS: [i64; 2] = [30 * 60, 2 * 3600];
/// `portfolio` : publication du portfolio, toujours seule (décision du
/// 14 décembre 2026). `social` : publication sur Instagram et la page
/// Facebook, toujours seule ; son `commit` est l'empreinte SHA-256 (64
/// caractères) de l'image et du texte (décision du 17 décembre 2026).
const ACTIONS: [&str; 5] = ["memoire", "dashu", "atelier", "portfolio", "social"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Genre {
    Demande,
    Enregistrement,
}

impl Genre {
    pub fn as_str(self) -> &'static str {
        match self {
            Genre::Demande => "demande",
            Genre::Enregistrement => "enregistrement",
        }
    }
}

/// 32 caractères hexadécimaux minuscules.
pub fn id_valide(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Un texte venu de l'extérieur, prêt à être affiché : retours à la ligne et
/// tabulations deviennent des espaces, les autres contrôles (C0, C1) et les
/// caractères invisibles de format (sens d'écriture, largeur nulle) sont
/// retirés.
pub fn clean(text: &str) -> String {
    let invisible = |c: char| {
        matches!(c,
            '\u{00AD}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}' | '\u{FEFF}')
    };
    text.chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' => Some(' '),
            c if c.is_control() || invisible(c) => None,
            c => Some(c),
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let cut: String = text.chars().take(max - 1).collect();
        format!("{cut}…")
    }
}

// ------------------------------------------------------- Octets déposés

/// L'en-tête commun des octets déposés.
#[derive(Deserialize)]
struct Entete {
    v: u64,
    genre: String,
    id: String,
}

/// Ce que dashu lit d'une demande : seulement de quoi écrire la notification.
/// Le reste (empreinte, résumé de `deploy/`…) n'est lu que par la page et
/// l'hôte.
#[derive(Deserialize)]
struct Demande {
    branche: String,
    commit: String,
    titre: String,
    actions: Vec<String>,
}

impl Demande {
    fn lire(octets: &[u8]) -> anyhow::Result<Self> {
        let demande: Self = serde_json::from_slice(octets).context("demande illisible")?;
        let longueur = if demande.social() { 64 } else { 40 };
        ensure!(
            demande.commit.len() == longueur
                && demande
                    .commit
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
            "commit : 40 caractères hexadécimaux attendus (64 pour social)"
        );
        ensure!(
            (1..=64).contains(&demande.branche.len())
                && demande
                    .branche
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-')),
            "branche invalide"
        );
        ensure!(
            (1..=ACTIONS.len()).contains(&demande.actions.len())
                && demande
                    .actions
                    .iter()
                    .all(|a| ACTIONS.contains(&a.as_str())),
            "actions : memoire, dashu, atelier, portfolio ou social seulement"
        );
        ensure!(
            !(demande.portfolio() || demande.social()) || demande.actions.len() == 1,
            "actions : portfolio et social vont seules"
        );
        Ok(demande)
    }

    fn court(&self) -> &str {
        &self.commit[..7]
    }

    fn portfolio(&self) -> bool {
        self.actions.iter().any(|a| a == "portfolio")
    }

    fn social(&self) -> bool {
        self.actions.iter().any(|a| a == "social")
    }
}

/// Vérifie les octets d'un dépôt et en donne le genre : du JSON, `v` à 1,
/// l'identifiant de la commande, un genre connu, et pour une demande les
/// champs que la notification lira.
fn lire_octets(id: &str, octets: &[u8]) -> anyhow::Result<Genre> {
    let entete: Entete =
        serde_json::from_slice(octets).context("les octets ne sont pas du JSON")?;
    ensure!(entete.v == 1, "version inconnue : 1 attendu");
    ensure!(
        entete.id == id,
        "l'identifiant des octets n'est pas celui donné"
    );
    match entete.genre.as_str() {
        "demande" => {
            Demande::lire(octets)?;
            Ok(Genre::Demande)
        }
        "enregistrement" => Ok(Genre::Enregistrement),
        _ => bail!("genre inconnu : demande ou enregistrement attendu"),
    }
}

// ------------------------------------------------- Ce que l'hôte commande

/// Les lignes `attente` dont la date est passée deviennent `expiree`.
async fn expirer(db: &SqlitePool, now: i64) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE validations SET statut = 'expiree' WHERE statut = 'attente' AND expire_le <= ?",
        now
    )
    .execute(db)
    .await?;
    Ok(())
}

/// `deposer <id> <expire>` : range les octets tels quels. La ligne active
/// précédente (`attente`) passe à `annulee`, dans la même transaction.
pub async fn deposer(
    db: &SqlitePool,
    id: &str,
    expire: &str,
    octets: &[u8],
    now: i64,
) -> anyhow::Result<()> {
    ensure!(
        id_valide(id),
        "identifiant invalide : 32 caractères hexadécimaux (0-9, a-f) attendus"
    );
    ensure!(
        !expire.is_empty() && expire.len() <= 12 && expire.bytes().all(|b| b.is_ascii_digit()),
        "date d'expiration invalide : des secondes Unix attendues"
    );
    let expire: i64 = expire.parse()?;
    ensure!(
        expire > now && expire <= now + MAX_VALIDITE,
        "date d'expiration hors bornes : dans les 24 heures qui viennent"
    );
    ensure!(
        octets.len() <= MAX_OCTETS_SOCIAL,
        "plus de {MAX_OCTETS_SOCIAL} octets déposés"
    );
    let genre = lire_octets(id, octets)?;
    // Au-delà de 16 Kio : seulement une publication sociale (son image).
    ensure!(
        octets.len() <= MAX_OCTETS || (genre == Genre::Demande && Demande::lire(octets)?.social()),
        "plus de {MAX_OCTETS} octets déposés"
    );

    expirer(db, now).await?;
    let mut tx = db.begin().await?;
    sqlx::query!("UPDATE validations SET statut = 'annulee' WHERE statut = 'attente'")
        .execute(&mut *tx)
        .await?;
    let genre = genre.as_str();
    sqlx::query!(
        "INSERT INTO validations (id, genre, octets, cree_le, expire_le) VALUES (?, ?, ?, ?, ?)",
        id,
        genre,
        octets,
        now,
        expire
    )
    .execute(&mut *tx)
    .await
    .context("identifiant déjà utilisé")?;
    tx.commit().await?;
    Ok(())
}

/// `lire <id>` : une ligne, `attente`, `non`, `oui <4 champs>` (demande) ou
/// `cle <3 champs>` (enregistrement). Une ligne close, expirée ou inconnue :
/// une erreur, et rien sur la sortie standard.
pub async fn lire(db: &SqlitePool, id: &str, now: i64) -> anyhow::Result<String> {
    ensure!(id_valide(id), "identifiant invalide");
    expirer(db, now).await?;
    let Some(row) = sqlx::query!("SELECT statut, reponse FROM validations WHERE id = ?", id)
        .fetch_optional(db)
        .await?
    else {
        bail!("demande inconnue");
    };
    match (row.statut.as_str(), row.reponse) {
        ("attente", _) => Ok("attente".into()),
        ("non", _) => Ok("non".into()),
        ("oui", Some(reponse)) => Ok(reponse),
        (statut, _) => bail!("demande close : {statut}"),
    }
}

/// `resultat <id> <faite|echouee|refusee>` : le texte du résultat, puis la
/// notification au passage suivant de [`remind`]. Seulement pour une demande
/// qui a reçu un Oui, et une seule fois.
pub async fn resultat(db: &SqlitePool, id: &str, statut: &str, texte: &[u8]) -> anyhow::Result<()> {
    ensure!(id_valide(id), "identifiant invalide");
    ensure!(
        matches!(statut, "faite" | "echouee" | "refusee"),
        "résultat inconnu : faite, echouee ou refusee attendus"
    );
    ensure!(
        texte.len() <= MAX_RESULTAT,
        "plus de {MAX_RESULTAT} octets de texte"
    );
    let texte = clean(&String::from_utf8_lossy(texte));
    let fait = sqlx::query!(
        "UPDATE validations SET statut = ?, resultat = ?
         WHERE id = ? AND genre = 'demande' AND statut = 'oui'",
        statut,
        texte,
        id
    )
    .execute(db)
    .await?
    .rows_affected();
    ensure!(
        fait == 1,
        "aucun Oui en attente de résultat pour cette demande"
    );
    Ok(())
}

/// `annuler <id>` : close une ligne encore ouverte (`attente`, `oui`, `non`).
/// Une ligne déjà close reste telle quelle ; une ligne inconnue est une
/// erreur.
pub async fn annuler(db: &SqlitePool, id: &str, now: i64) -> anyhow::Result<&'static str> {
    ensure!(id_valide(id), "identifiant invalide");
    expirer(db, now).await?;
    let fait = sqlx::query!(
        "UPDATE validations SET statut = 'annulee' WHERE id = ? AND statut IN ('attente', 'oui', 'non')",
        id
    )
    .execute(db)
    .await?
    .rows_affected();
    if fait == 1 {
        return Ok("annulée");
    }
    let existe = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!: i64" FROM validations WHERE id = ?"#,
        id
    )
    .fetch_one(db)
    .await?;
    ensure!(existe == 1, "demande inconnue");
    Ok("déjà close")
}

// ------------------------------------------------ Ce que la page répond

/// Les champs d'un Oui : ceux de l'assertion WebAuthn, en base64url.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Oui {
    #[serde(rename = "clientDataJSON")]
    client_data_json: String,
    #[serde(rename = "authenticatorData")]
    authenticator_data: String,
    signature: String,
    id: String,
}

/// Les champs d'un enregistrement : la clé publique (SPKI) de la passkey.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cle {
    #[serde(rename = "clientDataJSON")]
    client_data_json: String,
    spki: String,
    id: String,
}

/// Ce que la page de validation envoie : `{"oui":{…}}`, `{"non":true}` ou
/// `{"cle":{…}}`.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reponse {
    Oui(Oui),
    Non(bool),
    Cle(Cle),
}

/// Un champ base64url (sans remplissage, canonique) dont la taille décodée
/// est entre `min` et `max` octets.
fn champ(texte: &str, min: usize, max: usize) -> bool {
    // Le texte encodé est borné avant tout décodage.
    texte.len() <= max.div_ceil(3) * 4
        && URL_SAFE_NO_PAD
            .decode(texte)
            .is_ok_and(|octets| (min..=max).contains(&octets.len()))
}

impl Reponse {
    pub fn genre(&self) -> Genre {
        match self {
            Reponse::Oui(_) | Reponse::Non(_) => Genre::Demande,
            Reponse::Cle(_) => Genre::Enregistrement,
        }
    }

    /// Vérifie la forme de chaque champ (rien de plus : dashu ne vérifie pas
    /// la signature). Renvoie le statut et la ligne que l'hôte lira.
    pub fn verifier(&self) -> Result<(&'static str, Option<String>), &'static str> {
        match self {
            Reponse::Non(true) => Ok(("non", None)),
            Reponse::Non(false) => Err("« non » vaut true"),
            Reponse::Oui(oui) => {
                // clientDataJSON 1 Kio au plus, authenticatorData exactement
                // 37 octets (aucune extension), signature DER 72 octets au
                // plus, identifiant de passkey 1 023 octets au plus.
                if champ(&oui.client_data_json, 2, 1024)
                    && champ(&oui.authenticator_data, 37, 37)
                    && champ(&oui.signature, 8, 72)
                    && champ(&oui.id, 1, 1023)
                {
                    Ok((
                        "oui",
                        Some(format!(
                            "oui {} {} {} {}",
                            oui.client_data_json, oui.authenticator_data, oui.signature, oui.id
                        )),
                    ))
                } else {
                    Err("champ de la signature invalide")
                }
            }
            Reponse::Cle(cle) => {
                // SPKI d'une clé P-256 : 91 octets.
                if champ(&cle.client_data_json, 2, 1024)
                    && champ(&cle.spki, 91, 91)
                    && champ(&cle.id, 1, 1023)
                {
                    Ok((
                        "oui",
                        Some(format!(
                            "cle {} {} {}",
                            cle.client_data_json, cle.spki, cle.id
                        )),
                    ))
                } else {
                    Err("champ de la clé invalide")
                }
            }
        }
    }
}

/// Ce qu'une réponse de la page a donné.
#[derive(Debug, PartialEq, Eq)]
pub enum Issue {
    Acceptee,
    /// Ligne inconnue, annulée, expirée : 404.
    Introuvable,
    /// Déjà répondu : 409.
    Deja,
    /// Un Oui ou un Non pour un enregistrement, ou l'inverse : 400.
    MauvaisGenre,
    /// Un champ qui n'a pas la forme attendue : 400.
    Invalide(&'static str),
}

/// Range la réponse de la page (déjà vérifiée par [`Reponse::verifier`]).
/// Une seule réponse par ligne, seulement sur une ligne active.
pub async fn repondre(
    db: &SqlitePool,
    id: &str,
    reponse: &Reponse,
    now: i64,
) -> anyhow::Result<Issue> {
    let (statut, ligne) = match reponse.verifier() {
        Ok(vu) => vu,
        Err(pourquoi) => return Ok(Issue::Invalide(pourquoi)),
    };
    let Some(row) = sqlx::query!(
        "SELECT genre, statut, expire_le FROM validations WHERE id = ?",
        id
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(Issue::Introuvable);
    };
    if row.expire_le <= now || matches!(row.statut.as_str(), "annulee" | "expiree") {
        return Ok(Issue::Introuvable);
    }
    if row.statut != "attente" {
        return Ok(Issue::Deja);
    }
    if row.genre != reponse.genre().as_str() {
        return Ok(Issue::MauvaisGenre);
    }
    // Condition rejouée dans l'UPDATE : deux réponses qui se croisent, une
    // seule passe.
    let fait = sqlx::query!(
        "UPDATE validations SET statut = ?, reponse = ?, repondu_le = ?
         WHERE id = ? AND statut = 'attente' AND expire_le > ?",
        statut,
        ligne,
        now,
        id,
        now
    )
    .execute(db)
    .await?
    .rows_affected();
    Ok(if fait == 1 {
        Issue::Acceptee
    } else {
        Issue::Deja
    })
}

// ---------------------------------------------------------- Notifications

fn payload_demande(id: &str, genre: &str, octets: &[u8]) -> Option<Payload> {
    if genre == "enregistrement" {
        return Some(Payload {
            title: "Enregistrer la clé de validation".into(),
            body: "Touche pour enregistrer la clé de cet iPhone.".into(),
            url: format!("{ORIGIN}/#enregistrer={id}"),
            tag: format!("validation-{id}"),
        });
    }
    let demande = Demande::lire(octets).ok()?;
    if demande.social() {
        return Some(Payload {
            title: "Publication à valider".into(),
            body: format!(
                "social : publier {} « {} »",
                &demande.commit[..12],
                truncate(&clean(&demande.titre), 100)
            ),
            url: format!("{ORIGIN}/#{id}"),
            tag: format!("validation-{id}"),
        });
    }
    if demande.portfolio() {
        return Some(Payload {
            title: "Portfolio à publier".into(),
            body: format!(
                "portfolio : publier {} « {} »",
                demande.court(),
                truncate(&clean(&demande.titre), 100)
            ),
            url: format!("{ORIGIN}/#{id}"),
            tag: format!("validation-{id}"),
        });
    }
    let actions = demande
        .actions
        .iter()
        .map(|a| if a == "memoire" { "mémoire" } else { a })
        .collect::<Vec<_>>()
        .join(", ");
    Some(Payload {
        title: "Mise à jour à valider".into(),
        body: format!(
            "{} {} « {} » : {actions}",
            demande.branche,
            demande.court(),
            truncate(&clean(&demande.titre), 100)
        ),
        url: format!("{ORIGIN}/#{id}"),
        tag: format!("validation-{id}"),
    })
}

fn payload_resultat(id: &str, statut: &str, octets: &[u8], texte: &str) -> Option<Payload> {
    let demande = Demande::lire(octets).ok()?;
    let issue = match statut {
        "faite" => "faite",
        "echouee" => "échouée",
        _ => "refusée",
    };
    Some(Payload {
        title: if demande.social() {
            format!(
                "Publication Instagram et Facebook {issue} : {}",
                &demande.commit[..12]
            )
        } else if demande.portfolio() {
            format!("Publication du portfolio {issue} : {}", demande.court())
        } else {
            format!("Mise à jour {issue} : {}", demande.court())
        },
        body: clean(texte),
        url: "/".into(),
        tag: format!("validation-resultat-{id}"),
    })
}

/// Envoie à chaque appareil des comptes administrateurs ; combien sont partis.
async fn envoyer(state: &AppState, admins: &[i64], payload: &Payload) -> usize {
    let mut sent = 0;
    for &admin in admins {
        match push::notify(state, admin, payload, false).await {
            Ok(report) => sent += report.sent,
            Err(error) => tracing::warn!("validation : notification impossible ({error:#})"),
        }
    }
    sent
}

/// Renvoie une demande (ou un enregistrement) encore sans réponse, aux
/// délais de [`RAPPELS`] après sa première notification, à chaque appareil
/// des administrateurs. Un rappel est noté dans `push_sent` (clé
/// `validation-rappel:<id>:<n>`, au nom du premier administrateur) seulement
/// quand un appareil l'a accepté : sinon il est retenté à la passe suivante.
/// Titre et étiquette changent à chaque rappel, pour qu'il sonne au lieu de
/// remplacer sans bruit la notification précédente.
async fn rappeler(state: &AppState, admins: &[i64], now: i64) -> anyhow::Result<()> {
    let db = &state.db;
    let Some(&compte) = admins.first() else {
        return Ok(());
    };
    let ouvertes = sqlx::query_as::<_, (String, String, Vec<u8>, i64)>(
        "SELECT id, genre, octets, notifie_le FROM validations
         WHERE statut = 'attente' AND notifie_le IS NOT NULL AND expire_le > ?",
    )
    .bind(now)
    .fetch_all(db)
    .await?;
    for (id, genre, octets, notifie) in ouvertes {
        let faits: i64 =
            sqlx::query_scalar("SELECT count(*) FROM push_sent WHERE user_id = ? AND key LIKE ?")
                .bind(compte)
                .bind(format!("validation-rappel:{id}:%"))
                .fetch_one(db)
                .await?;
        let Some(&delai) = usize::try_from(faits).ok().and_then(|n| RAPPELS.get(n)) else {
            continue;
        };
        if now - notifie < delai {
            continue;
        }
        let Some(mut payload) = payload_demande(&id, &genre, &octets) else {
            continue;
        };
        payload.title = format!("Rappel : {}", payload.title);
        payload.tag = format!("{}-rappel{}", payload.tag, faits + 1);
        if envoyer(state, admins, &payload).await > 0 {
            sqlx::query("INSERT OR IGNORE INTO push_sent (user_id, key, sent_at) VALUES (?, ?, ?)")
                .bind(compte)
                .bind(format!("validation-rappel:{id}:{}", faits + 1))
                .bind(now)
                .execute(db)
                .await?;
        }
    }
    Ok(())
}

/// Une passe, appelée chaque minute par `push::remind` : expire les demandes
/// sans réponse, envoie la notification de chaque demande (ou
/// enregistrement) nouveau et de chaque résultat, une seule fois, à chaque
/// appareil du compte administrateur, renvoie deux fois ([`rappeler`]) une
/// demande restée sans réponse, puis efface les lignes de plus de 30 jours.
/// Une notification qui n'a atteint aucun appareil (aucun abonné, service
/// injoignable) est retentée à la passe suivante, jusqu'à l'expiration de la
/// demande.
pub async fn remind(state: &AppState, now: i64) -> anyhow::Result<()> {
    let db = &state.db;
    expirer(db, now).await?;
    let admins = sqlx::query_scalar!(r#"SELECT id AS "id!" FROM users WHERE is_admin = 1"#)
        .fetch_all(db)
        .await?;

    let nouvelles = sqlx::query!(
        r#"SELECT id AS "id!", genre, octets FROM validations
           WHERE statut = 'attente' AND notifie_le IS NULL"#
    )
    .fetch_all(db)
    .await?;
    for row in nouvelles {
        let sent = match payload_demande(&row.id, &row.genre, &row.octets) {
            Some(payload) => envoyer(state, &admins, &payload).await,
            None => {
                // Impossible tant que seul `deposer` écrit : ne pas réessayer.
                tracing::warn!(id = row.id, "validation : demande illisible, non notifiée");
                1
            }
        };
        if sent > 0 {
            sqlx::query!(
                "UPDATE validations SET notifie_le = ? WHERE id = ? AND notifie_le IS NULL",
                now,
                row.id
            )
            .execute(db)
            .await?;
        }
    }

    rappeler(state, &admins, now).await?;

    let limite = now - GRACE_RESULTAT;
    let resultats = sqlx::query!(
        r#"SELECT id AS "id!", statut, octets, resultat FROM validations
           WHERE statut IN ('faite', 'echouee', 'refusee') AND resultat_notifie_le IS NULL
             AND expire_le > ?"#,
        limite
    )
    .fetch_all(db)
    .await?;
    for row in resultats {
        let sent = match payload_resultat(
            &row.id,
            &row.statut,
            &row.octets,
            row.resultat.as_deref().unwrap_or_default(),
        ) {
            Some(payload) => envoyer(state, &admins, &payload).await,
            None => 1,
        };
        if sent > 0 {
            sqlx::query!(
                "UPDATE validations SET resultat_notifie_le = ? WHERE id = ? AND resultat_notifie_le IS NULL",
                now,
                row.id
            )
            .execute(db)
            .await?;
        }
    }

    let vieux = now - GARDE;
    sqlx::query!("DELETE FROM validations WHERE cree_le < ?", vieux)
        .execute(db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiants() {
        assert!(id_valide(&"a0".repeat(16)));
        assert!(!id_valide(&"A0".repeat(16)));
        assert!(!id_valide(&"a0".repeat(15)));
        assert!(!id_valide(&format!("{}g", "a".repeat(31))));
        assert!(!id_valide(""));
    }

    #[test]
    fn texte_nettoye() {
        assert_eq!(clean("a\nb\tc\u{0}d\u{7f}e\u{85}f"), "a b cdef");
        // Sens d'écriture inversé, largeur nulle, marque d'ordre des octets.
        assert_eq!(clean("a\u{202e}b\u{200b}c\u{feff}d\u{2066}e"), "abcde");
        assert_eq!(clean("  Équipe ✔  "), "Équipe ✔");
    }

    #[test]
    fn demande_du_portfolio() {
        let octets = |actions: &str| {
            format!(
                r#"{{"branche":"main","commit":"{}","titre":"Nouvelle page","actions":{actions}}}"#,
                "ab".repeat(20)
            )
        };
        let p = payload_demande(
            &"a0".repeat(16),
            "demande",
            octets(r#"["portfolio"]"#).as_bytes(),
        )
        .expect("demande du portfolio");
        assert_eq!(p.title, "Portfolio à publier");
        assert_eq!(p.body, "portfolio : publier abababa « Nouvelle page »");
        assert!(Demande::lire(octets(r#"["dashu","portfolio"]"#).as_bytes()).is_err());
        assert!(Demande::lire(octets(r#"["memoire","dashu"]"#).as_bytes()).is_ok());
    }

    #[test]
    fn demande_sociale() {
        let octets = |commit: &str, actions: &str| {
            format!(
                r#"{{"branche":"instagram-facebook","commit":"{commit}","titre":"Nouveau menu","actions":{actions}}}"#
            )
        };
        let e = "cd".repeat(32);
        let p = payload_demande(
            &"a0".repeat(16),
            "demande",
            octets(&e, r#"["social"]"#).as_bytes(),
        )
        .expect("demande sociale");
        assert_eq!(p.title, "Publication à valider");
        assert_eq!(p.body, "social : publier cdcdcdcdcdcd « Nouveau menu »");
        // L'empreinte : 64 caractères pour social, 40 (un commit) pour le reste.
        assert!(Demande::lire(octets(&"cd".repeat(20), r#"["social"]"#).as_bytes()).is_err());
        assert!(Demande::lire(octets(&e, r#"["dashu"]"#).as_bytes()).is_err());
        assert!(Demande::lire(octets(&e, r#"["social","dashu"]"#).as_bytes()).is_err());
        let r = payload_resultat(
            &"a0".repeat(16),
            "faite",
            octets(&e, r#"["social"]"#).as_bytes(),
            "ok",
        )
        .expect("résultat");
        assert_eq!(
            r.title,
            "Publication Instagram et Facebook faite : cdcdcdcdcdcd"
        );
    }

    #[test]
    fn champs_base64url() {
        let b = |n: usize| URL_SAFE_NO_PAD.encode(vec![7u8; n]);
        assert!(champ(&b(37), 37, 37));
        assert!(!champ(&b(36), 37, 37));
        assert!(!champ(&b(38), 37, 37));
        assert!(!champ(&format!("{}=", b(37)), 37, 37), "remplissage");
        // Les mêmes deux octets (0xfb 0xff) : base64url oui, base64 classique non.
        assert!(champ("-_8", 2, 2));
        assert!(!champ("+/8", 2, 2), "base64 classique");
        assert!(!champ("", 1, 4));
        // Un dernier caractère non canonique (bits restants non nuls).
        assert!(!champ("AAB", 1, 4));
        assert!(!champ(&"A".repeat(5000), 1, 1024));
    }
}
