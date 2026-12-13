//! Le gardien de quota.
//!
//! La barre d'état de chaque session Claude envoie un relevé par fenêtre
//! (5 heures, 7 jours) : pourcentage consommé et date de remise à zéro. Le
//! service garde le dernier relevé par compte et par fenêtre, et en tire un
//! verdict :
//!
//! * **alerte** à 95 % (« Prépare-toi à basculer ») et à 98 % (« Bascule
//!   maintenant vers le compte X »), X étant le compte qui a le plus de
//!   marge (100 moins son plus fort pourcentage ; une fenêtre dont la remise
//!   à zéro est passée est reportée à la prochaine et compte pour 0 %) ;
//! * **rythme** : la part écoulée de la fenêtre (`modele::rythme`), par
//!   compte et cumulé (moyenne des pourcentages contre moyenne des parts
//!   écoulées, sur 7 jours) ;
//! * **compte conseillé**, hors alerte : celui qui a le plus de retard sur
//!   son rythme de 7 jours, parmi les comptes sous 95 %.
//!
//! **Le gardien ne change jamais de compte** : il prévient, c'est tout.
//! Calculs purs (`verdict`, à dates fixées dans les tests), stockage à part.

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::modele::{
    Alerte, COMPTES_MAX, FENETRE_5H, FENETRE_5H_SECS, FENETRE_7J, FENETRE_7J_SECS, Fenetre,
    NIVEAU_BASCULER, NIVEAU_PREPARER, QUOTA_ALERTE, QUOTA_BASCULE, QuotaCompte, QuotaEtat,
    QuotaReleve, lire_fenetre,
};

/// Un point d'historique par compte, fenêtre et tranche de cette durée.
const HISTORIQUE_TRANCHE_SECS: i64 = 300;
/// Points au plus dans une réponse de `GET /api/quota/historique`.
pub const HISTORIQUE_QUOTA_LIGNES_MAX: i64 = 20_000;

/// Un relevé tel que l'index le garde.
#[derive(Clone, Debug, PartialEq, sqlx::FromRow, Serialize, Deserialize)]
pub struct Releve {
    pub compte: String,
    pub fenetre: String,
    pub pourcentage: f64,
    pub resets_at: i64,
    pub releve_at: i64,
}

/// La réponse de `GET /api/quota/historique` : des chiffres seulement.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoriqueQuota {
    pub depuis: i64,
    pub jusqua: i64,
    /// Du plus ancien au plus récent.
    pub points: Vec<Releve>,
    /// Plus de `HISTORIQUE_QUOTA_LIGNES_MAX` points : les plus anciens manquent.
    pub tronque: bool,
}

/// Le rythme des comptes cumulés, sur la fenêtre de 7 jours.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RythmeCumule {
    /// Moyenne des pourcentages consommés.
    pub pourcentage: f64,
    /// Moyenne des parts écoulées.
    pub rythme: f64,
    /// `pourcentage - rythme` : positif, en avance ; négatif, en retard.
    pub ecart: f64,
}

/// Le verdict complet du gardien : l'état (DTO `QuotaEtat`, champs à plat),
/// plus le rythme cumulé et le compte conseillé. Un lecteur de `QuotaEtat`
/// ignore ces deux champs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    #[serde(flatten)]
    pub etat: QuotaEtat,
    #[serde(default)]
    pub cumul: Option<RythmeCumule>,
    /// Hors alerte : le compte à utiliser pour garder les deux au même
    /// rythme.
    #[serde(default)]
    pub conseille: Option<String>,
}

/// Une étiquette de compte : 1 à 24 caractères parmi `a-z`, `0-9` et `-`.
/// Jamais une adresse e-mail.
pub fn compte_valide(compte: &str) -> bool {
    (1..=24).contains(&compte.len())
        && compte
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Les comptes que le service accepte. Un jeton « journal » volé pourrait
/// sinon créer des comptes à volonté, et leurs étiquettes finiraient dans
/// `contexte`, lu par Claude au début de chaque session.
///
/// * `MEMOIRE_COMPTES` réglé (étiquettes séparées par des virgules) : ces
///   comptes seulement ;
/// * sinon : `COMPTES_MAX` comptes distincts au plus, de tous les temps
///   (relevés de quota, runs et usage de la conversation principale
///   confondus) ; un cinquième est refusé.
#[derive(Default)]
pub struct GardeComptes {
    /// Les comptes permis, si `MEMOIRE_COMPTES` est réglé.
    pub autorises: Option<Vec<String>>,
    /// Pris pendant « vérifier puis enregistrer » : deux dépôts en même
    /// temps ne dépassent pas le plafond.
    verrou: tokio::sync::Mutex<()>,
}

impl GardeComptes {
    pub fn new(autorises: Option<Vec<String>>) -> Self {
        GardeComptes {
            autorises,
            verrou: tokio::sync::Mutex::new(()),
        }
    }

    /// Lit `MEMOIRE_COMPTES` : étiquettes séparées par des virgules ; les
    /// étiquettes invalides sont ignorées. `None` si la variable est vide ou
    /// absente.
    pub fn depuis_texte(texte: Option<&str>) -> Option<Vec<String>> {
        let liste: Vec<String> = texte?
            .split(',')
            .map(|c| c.trim().to_string())
            .filter(|c| compte_valide(c))
            .collect();
        (!liste.is_empty()).then_some(liste)
    }

    /// Vérifie qu'un compte peut écrire ; l'appelant garde le verrou rendu
    /// jusqu'à avoir enregistré son relevé ou son run.
    pub async fn verifier(
        &self,
        pool: &SqlitePool,
        compte: &str,
    ) -> Result<tokio::sync::MutexGuard<'_, ()>, String> {
        self.verifier_tous(pool, &[compte]).await
    }

    /// Comme `verifier`, pour plusieurs comptes d'un coup (un seul verrou).
    pub async fn verifier_tous(
        &self,
        pool: &SqlitePool,
        comptes: &[&str],
    ) -> Result<tokio::sync::MutexGuard<'_, ()>, String> {
        let garde = self.verrou.lock().await;
        if let Some(autorises) = &self.autorises {
            return match comptes.iter().find(|c| !autorises.iter().any(|a| a == **c)) {
                None => Ok(garde),
                Some(c) => Err(format!(
                    "compte « {c} » refusé : le service n'accepte que les comptes de MEMOIRE_COMPTES"
                )),
            };
        }
        let connus: Vec<(String,)> = sqlx::query_as(
            "SELECT compte FROM quota UNION SELECT compte FROM runs
             UNION SELECT compte FROM usage_runs WHERE agent = 'principal'",
        )
        .fetch_all(pool)
        .await
        .map_err(|e| {
            tracing::error!("comptes connus : {e}");
            "erreur interne".to_string()
        })?;
        let mut nouveaux: Vec<&str> = Vec::new();
        for c in comptes {
            if !connus.iter().any(|(k,)| k == c) && !nouveaux.contains(c) {
                nouveaux.push(c);
            }
        }
        if let Some(premier) = nouveaux.first()
            && connus.len() + nouveaux.len() > COMPTES_MAX
        {
            return Err(format!(
                "compte « {premier} » refusé : {COMPTES_MAX} comptes distincts au plus (réglage MEMOIRE_COMPTES pour nommer ceux qui sont permis)"
            ));
        }
        Ok(garde)
    }
}

/// Vérifie un relevé reçu ; message en français.
pub fn valider(releve: &QuotaReleve) -> Result<(), String> {
    if !compte_valide(&releve.compte) {
        return Err(
            "étiquette de compte invalide : minuscules sans accent, chiffres et -, 24 caractères au plus"
                .into(),
        );
    }
    if releve.fenetre != FENETRE_5H && releve.fenetre != FENETRE_7J {
        return Err(format!(
            "fenêtre inconnue : {FENETRE_5H} ou {FENETRE_7J} attendu"
        ));
    }
    if !releve.pourcentage.is_finite() || !(0.0..=100.0).contains(&releve.pourcentage) {
        return Err("pourcentage hors de 0 à 100".into());
    }
    if releve.resets_at <= 0 {
        return Err("resets_at manquant".into());
    }
    Ok(())
}

/// Enregistre un relevé, au plus un par minute par compte et par fenêtre
/// (sauf s'il est plus haut que l'enregistré, ou à partir du seuil
/// d'alerte : il passe toujours). Rend vrai s'il a été gardé.
///
/// Un relevé plus haut passe toujours : sans cela, un relevé périmé arrivé
/// quelques secondes avant le bon (celui de `get_usage`) faisait jeter le
/// bon par le répit d'une minute (constaté le 11 décembre 2026).
///
/// Garde-fou : dans une même fenêtre, le pourcentage consommé ne baisse
/// jamais. Un relevé est donc ignoré (sans erreur) si un relevé existe, si
/// sa fenêtre n'est pas finie (`resets_at` après `now`), si le nouveau est
/// dans la même fenêtre (`resets_at` à moins d'une demi-durée d'écart ; la
/// barre d'état et `get_usage` diffèrent d'une dizaine de minutes) et si son
/// pourcentage est plus bas. C'est une barre d'état périmée, d'une session
/// qui vient de démarrer. La condition est dans la requête : atomique.
pub async fn enregistrer(pool: &SqlitePool, releve: &QuotaReleve, now: i64) -> sqlx::Result<bool> {
    let duree = if releve.fenetre == FENETRE_5H {
        FENETRE_5H_SECS
    } else {
        FENETRE_7J_SECS
    };
    let done = sqlx::query(
        "INSERT INTO quota (compte, fenetre, pourcentage, resets_at, releve_at) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (compte, fenetre) DO UPDATE SET
            pourcentage = excluded.pourcentage, resets_at = excluded.resets_at, releve_at = excluded.releve_at
         WHERE (quota.releve_at <= ? OR excluded.pourcentage > quota.pourcentage OR excluded.pourcentage >= ?)
           AND NOT (quota.resets_at > ?
                    AND abs(excluded.resets_at - quota.resets_at) < ?
                    AND excluded.pourcentage < quota.pourcentage)",
    )
    .bind(&releve.compte)
    .bind(&releve.fenetre)
    .bind(releve.pourcentage)
    .bind(releve.resets_at)
    .bind(now)
    .bind(now - 60)
    .bind(QUOTA_ALERTE)
    .bind(now)
    .bind(duree / 2)
    .execute(pool)
    .await?;
    let garde = done.rows_affected() > 0;
    if garde {
        // Le dernier relevé retenu de la tranche de 5 minutes remplace les
        // précédents : un point par tranche.
        sqlx::query(
            "INSERT INTO quota_releves (compte, fenetre, tranche, pourcentage, resets_at, releve_at)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT (compte, fenetre, tranche) DO UPDATE SET
                pourcentage = excluded.pourcentage, resets_at = excluded.resets_at, releve_at = excluded.releve_at",
        )
        .bind(&releve.compte)
        .bind(&releve.fenetre)
        .bind(now / HISTORIQUE_TRANCHE_SECS)
        .bind(releve.pourcentage)
        .bind(releve.resets_at)
        .bind(now)
        .execute(pool)
        .await?;
    }
    Ok(garde)
}

/// Les points de `[depuis, jusqua[`, du plus ancien au plus récent ; les
/// `HISTORIQUE_QUOTA_LIGNES_MAX` plus récents au plus (`true` si coupé).
pub async fn historique(
    pool: &SqlitePool,
    depuis: i64,
    jusqua: i64,
) -> sqlx::Result<(Vec<Releve>, bool)> {
    let mut points: Vec<Releve> = sqlx::query_as(
        "SELECT compte, fenetre, pourcentage, resets_at, releve_at FROM quota_releves
         WHERE releve_at >= ? AND releve_at < ? ORDER BY releve_at DESC LIMIT ?",
    )
    .bind(depuis)
    .bind(jusqua)
    .bind(HISTORIQUE_QUOTA_LIGNES_MAX + 1)
    .fetch_all(pool)
    .await?;
    let coupe = points.len() as i64 > HISTORIQUE_QUOTA_LIGNES_MAX;
    points.truncate(HISTORIQUE_QUOTA_LIGNES_MAX as usize);
    points.reverse();
    Ok((points, coupe))
}

/// Rétention : efface les points de plus de `jours` jours ; rend leur nombre.
pub async fn purger_releves(pool: &SqlitePool, now: i64, jours: i64) -> sqlx::Result<u64> {
    let done = sqlx::query("DELETE FROM quota_releves WHERE releve_at < ?")
        .bind(now - jours * 86_400)
        .execute(pool)
        .await?;
    Ok(done.rows_affected())
}

pub async fn releves(pool: &SqlitePool) -> sqlx::Result<Vec<Releve>> {
    sqlx::query_as(
        "SELECT compte, fenetre, pourcentage, resets_at, releve_at FROM quota ORDER BY compte, fenetre",
    )
    .fetch_all(pool)
    .await
}

/// Le verdict d'après les relevés en base.
pub async fn etat(pool: &SqlitePool, now: i64) -> sqlx::Result<Verdict> {
    Ok(verdict(&releves(pool).await?, now))
}

/// Pourcentage effectif d'une fenêtre : 0 si sa remise à zéro est passée
/// (`verdict` a déjà reporté les fenêtres dépassées ; ceci protège un
/// `Fenetre` venu d'ailleurs).
fn effectif(f: &Fenetre, now: i64) -> f64 {
    if f.resets_at <= now {
        0.0
    } else {
        f.pourcentage
    }
}

/// Le plus fort pourcentage effectif d'un compte.
fn plus_fort(c: &QuotaCompte, now: i64) -> f64 {
    [&c.five_hour, &c.seven_day]
        .into_iter()
        .flatten()
        .map(|f| effectif(f, now))
        .fold(0.0, f64::max)
}

/// Le compte vers lequel basculer depuis `compte`, à `p` % : celui qui a le
/// plus de marge, s'il en a plus que `compte`.
pub fn vers(comptes: &[QuotaCompte], compte: &str, p: f64, now: i64) -> Option<String> {
    comptes
        .iter()
        .filter(|o| o.compte != compte)
        .map(|o| (o, 100.0 - plus_fort(o, now)))
        .filter(|(_, marge)| *marge > 100.0 - p)
        .max_by(|a, b| {
            a.1.total_cmp(&b.1)
                .then_with(|| b.0.compte.cmp(&a.0.compte))
        })
        .map(|(o, _)| o.compte.clone())
}

pub fn nom_fenetre(fenetre: &str) -> &'static str {
    if fenetre == FENETRE_5H { "5 h" } else { "7 j" }
}

/// « en avance de 12 points », « en retard de 3 points », « au rythme ».
pub fn ecart_texte(pourcentage: f64, rythme: f64) -> String {
    let ecart = (pourcentage - rythme).round() as i64;
    match ecart {
        0 => "au rythme".into(),
        1 => "en avance de 1 point".into(),
        -1 => "en retard de 1 point".into(),
        e if e > 0 => format!("en avance de {e} points"),
        e => format!("en retard de {} points", -e),
    }
}

/// Le verdict du gardien, à l'instant `now`. Fonction pure.
pub fn verdict(releves: &[Releve], now: i64) -> Verdict {
    let mut comptes: Vec<QuotaCompte> = Vec::new();
    for r in releves {
        let i = match comptes.iter().position(|c| c.compte == r.compte) {
            Some(i) => i,
            None => {
                comptes.push(QuotaCompte {
                    compte: r.compte.clone(),
                    five_hour: None,
                    seven_day: None,
                });
                comptes.len() - 1
            }
        };
        let secs = if r.fenetre == FENETRE_5H {
            FENETRE_5H_SECS
        } else {
            FENETRE_7J_SECS
        };
        // Fenêtre lue une seule fois (`lire_fenetre`) : remise à zéro passée
        // reportée, pourcentage estimé à 0, rythme de la fenêtre reportée.
        let lue = lire_fenetre(r.pourcentage, r.resets_at, now, secs);
        let f = Fenetre {
            pourcentage: lue.pourcentage,
            resets_at: lue.resets_at,
            releve_at: r.releve_at,
            rythme: Some(lue.rythme),
        };
        if r.fenetre == FENETRE_5H {
            comptes[i].five_hour = Some(f);
        } else {
            comptes[i].seven_day = Some(f);
        }
    }
    comptes.sort_by(|a, b| a.compte.cmp(&b.compte));

    // L'alerte : la fenêtre la plus haute à partir de 95 %.
    let mut pire: Option<(&QuotaCompte, &str, f64)> = None;
    for c in &comptes {
        for (nom, f) in [(FENETRE_5H, &c.five_hour), (FENETRE_7J, &c.seven_day)] {
            let Some(f) = f else { continue };
            let p = effectif(f, now);
            if p >= QUOTA_ALERTE && pire.is_none_or(|(_, _, q)| p > q) {
                pire = Some((c, nom, p));
            }
        }
    }
    let alerte = pire.map(|(c, fenetre, p)| {
        let vers = vers(&comptes, &c.compte, p, now);
        let basculer = p >= QUOTA_BASCULE;
        let etat = format!("{} à {} % ({})", c.compte, p.round(), nom_fenetre(fenetre));
        let message = match (basculer, &vers) {
            (true, Some(v)) => format!("Bascule maintenant vers le compte {v} : {etat}."),
            (true, None) => {
                format!("Bascule maintenant : {etat}, aucun autre compte n'a de marge.")
            }
            (false, Some(v)) => format!("Prépare-toi à basculer (vers {v}) : {etat}."),
            (false, None) => format!("Prépare-toi à basculer : {etat}."),
        };
        Alerte {
            niveau: if basculer {
                NIVEAU_BASCULER
            } else {
                NIVEAU_PREPARER
            }
            .into(),
            compte: c.compte.clone(),
            fenetre: fenetre.into(),
            vers,
            message,
        }
    });

    // Rythme cumulé, sur 7 jours.
    let sept: Vec<(f64, f64)> = comptes
        .iter()
        .filter_map(|c| c.seven_day.as_ref())
        .map(|f| (effectif(f, now), f.rythme.unwrap_or(0.0)))
        .collect();
    let cumul = (!sept.is_empty()).then(|| {
        let n = sept.len() as f64;
        let pourcentage = sept.iter().map(|s| s.0).sum::<f64>() / n;
        let rythme = sept.iter().map(|s| s.1).sum::<f64>() / n;
        RythmeCumule {
            pourcentage,
            rythme,
            ecart: pourcentage - rythme,
        }
    });

    // Conseillé : le plus en retard sur son rythme de 7 jours, sous 95 %.
    let conseille = if alerte.is_some() {
        None
    } else {
        comptes
            .iter()
            .filter(|c| plus_fort(c, now) < QUOTA_ALERTE)
            .filter_map(|c| {
                let f = c.seven_day.as_ref()?;
                Some((c, effectif(f, now) - f.rythme.unwrap_or(0.0)))
            })
            .min_by(|a, b| {
                a.1.total_cmp(&b.1)
                    .then_with(|| a.0.compte.cmp(&b.0.compte))
            })
            .map(|(c, _)| c.compte.clone())
    };

    Verdict {
        etat: QuotaEtat { comptes, alerte },
        cumul,
        conseille,
    }
}

/// La ligne de quota de `contexte`, compacte.
pub fn ligne(v: &Verdict, now: i64) -> String {
    if v.etat.comptes.is_empty() {
        return "Quota : aucun relevé.".into();
    }
    let mut parts = Vec::new();
    for c in &v.etat.comptes {
        let mut s = c.compte.clone();
        if let Some(f) = &c.five_hour {
            s.push_str(&format!(" 5 h {} %", effectif(f, now).round()));
        }
        if let Some(f) = &c.seven_day {
            let p = effectif(f, now);
            let r = f.rythme.unwrap_or(0.0);
            s.push_str(&format!(
                " · 7 j {} % (rythme {} %, {})",
                p.round(),
                r.round(),
                ecart_texte(p, r)
            ));
        }
        parts.push(s);
    }
    let mut out = format!("Quota : {}", parts.join(" ; "));
    if v.etat.comptes.len() > 1
        && let Some(c) = &v.cumul
    {
        out.push_str(&format!(
            " ; cumulé 7 j {} % (rythme {} %)",
            c.pourcentage.round(),
            c.rythme.round()
        ));
    }
    if let Some(a) = &v.etat.alerte {
        out.push_str(&format!(". ALERTE : {}", a.message));
    } else if let Some(c) = &v.conseille {
        out.push_str(&format!(". Compte conseillé : {c}."));
    } else {
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_796_731_200;

    fn rel(compte: &str, fenetre: &str, p: f64, resets_at: i64) -> Releve {
        Releve {
            compte: compte.into(),
            fenetre: fenetre.into(),
            pourcentage: p,
            resets_at,
            releve_at: 0,
        }
    }

    fn sept(v: &Verdict, compte: &str) -> Fenetre {
        v.etat
            .comptes
            .iter()
            .find(|c| c.compte == compte)
            .unwrap()
            .seven_day
            .clone()
            .unwrap()
    }

    #[test]
    fn fenetre_de_7_jours_depassee_d_un_peu() {
        // Remise à zéro il y a 1 jour : nouvelle fenêtre, 1/7 écoulé.
        let resets = NOW - 86_400;
        let v = verdict(&[rel("perso", FENETRE_7J, 80.0, resets)], NOW);
        let f = sept(&v, "perso");
        assert_eq!(f.pourcentage, 0.0);
        assert_eq!(f.resets_at, resets + FENETRE_7J_SECS);
        assert!((f.rythme.unwrap() - 100.0 / 7.0).abs() < 1e-9);
        let l = ligne(&v, NOW);
        assert!(
            l.contains("perso · 7 j 0 % (rythme 14 %, en retard de 14 points)"),
            "{l}"
        );
    }

    #[test]
    fn fenetre_de_7_jours_depassee_de_plusieurs_fenetres() {
        // Dépassée de 2 fenêtres et demie : k = 3, 50 % écoulés.
        let resets = NOW - 2 * FENETRE_7J_SECS - FENETRE_7J_SECS / 2;
        let v = verdict(&[rel("perso", FENETRE_7J, 80.0, resets)], NOW);
        let f = sept(&v, "perso");
        assert_eq!(f.resets_at, resets + 3 * FENETRE_7J_SECS);
        assert!(f.resets_at > NOW);
        assert!((f.rythme.unwrap() - 50.0).abs() < 1e-9);
        // Pile à la remise à zéro : nouvelle fenêtre, 0 % écoulé.
        let v = verdict(&[rel("perso", FENETRE_7J, 80.0, NOW)], NOW);
        let f = sept(&v, "perso");
        assert_eq!(f.resets_at, NOW + FENETRE_7J_SECS);
        assert_eq!(f.rythme.unwrap(), 0.0);
    }

    #[test]
    fn fenetre_de_5_heures_depassee() {
        // Remise à zéro il y a 1 h : 1/5 écoulé, 0 % consommé.
        let resets = NOW - 3600;
        let v = verdict(&[rel("perso", FENETRE_5H, 97.0, resets)], NOW);
        let f = v.etat.comptes[0].five_hour.clone().unwrap();
        assert_eq!(f.pourcentage, 0.0);
        assert_eq!(f.resets_at, resets + FENETRE_5H_SECS);
        assert!((f.rythme.unwrap() - 20.0).abs() < 1e-9);
        assert!(v.etat.alerte.is_none());
    }

    #[test]
    fn cumul_et_conseil_apres_remise_a_zero() {
        // « perso » : semaine remise à zéro il y a 1 jour, sans relevé depuis
        // (0 %, rythme 14 %). « ecole » : mi-semaine à 50 % (rythme 50 %).
        let v = verdict(
            &[
                rel("perso", FENETRE_7J, 90.0, NOW - 86_400),
                rel("ecole", FENETRE_7J, 50.0, NOW + FENETRE_7J_SECS / 2),
            ],
            NOW,
        );
        let cumul = v.cumul.clone().unwrap();
        assert!((cumul.pourcentage - 25.0).abs() < 1e-9);
        assert!((cumul.rythme - (100.0 / 7.0 + 50.0) / 2.0).abs() < 1e-9);
        // perso : 0 - 14 = -14 ; ecole : 50 - 50 = 0 : perso est en retard.
        assert_eq!(v.conseille.as_deref(), Some("perso"));
        let l = ligne(&v, NOW);
        assert!(
            l.contains("ecole · 7 j 50 % (rythme 50 %, au rythme)"),
            "{l}"
        );
        assert!(
            l.contains("perso · 7 j 0 % (rythme 14 %, en retard de 14 points)"),
            "{l}"
        );
        assert!(l.ends_with("Compte conseillé : perso."), "{l}");
    }

    #[test]
    fn ecarts() {
        assert_eq!(ecart_texte(62.0, 50.0), "en avance de 12 points");
        assert_eq!(ecart_texte(47.0, 50.0), "en retard de 3 points");
        assert_eq!(ecart_texte(50.2, 50.0), "au rythme");
    }

    #[test]
    fn comptes() {
        assert!(compte_valide("perso"));
        assert!(compte_valide("perso-2"));
        assert!(compte_valide(&"a".repeat(24)));
        assert!(!compte_valide(&"a".repeat(25)));
        assert!(!compte_valide("école"));
        assert!(!compte_valide("a_b"));
        assert!(!compte_valide("Perso"));
        assert!(!compte_valide("remi@example.com"));
        assert!(!compte_valide(""));
    }

    #[test]
    fn comptes_de_l_environnement() {
        assert_eq!(GardeComptes::depuis_texte(None), None);
        assert_eq!(GardeComptes::depuis_texte(Some(" , ")), None);
        assert_eq!(
            GardeComptes::depuis_texte(Some("perso, taff,Mauvais,a@b")),
            Some(vec!["perso".to_string(), "taff".to_string()])
        );
    }
}
