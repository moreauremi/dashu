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
//!   à zéro est passée compte pour 0 %) ;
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
    QuotaReleve, rythme,
};

/// Un relevé tel que l'index le garde.
#[derive(Clone, Debug, PartialEq, sqlx::FromRow)]
pub struct Releve {
    pub compte: String,
    pub fenetre: String,
    pub pourcentage: f64,
    pub resets_at: i64,
    pub releve_at: i64,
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
///   (relevés de quota et runs confondus) ; un cinquième est refusé.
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
        let connus: Vec<(String,)> =
            sqlx::query_as("SELECT compte FROM quota UNION SELECT compte FROM runs")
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
/// (sauf à partir du seuil d'alerte : il passe toujours). Rend vrai s'il a
/// été gardé.
pub async fn enregistrer(pool: &SqlitePool, releve: &QuotaReleve, now: i64) -> sqlx::Result<bool> {
    let done = sqlx::query(
        "INSERT INTO quota (compte, fenetre, pourcentage, resets_at, releve_at) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (compte, fenetre) DO UPDATE SET
            pourcentage = excluded.pourcentage, resets_at = excluded.resets_at, releve_at = excluded.releve_at
         WHERE quota.releve_at <= ? OR excluded.pourcentage >= ?",
    )
    .bind(&releve.compte)
    .bind(&releve.fenetre)
    .bind(releve.pourcentage)
    .bind(releve.resets_at)
    .bind(now)
    .bind(now - 60)
    .bind(QUOTA_ALERTE)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() > 0)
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

/// Pourcentage effectif d'une fenêtre : 0 si sa remise à zéro est passée.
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

fn nom_fenetre(fenetre: &str) -> &'static str {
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
        let f = Fenetre {
            pourcentage: r.pourcentage,
            resets_at: r.resets_at,
            releve_at: r.releve_at,
            rythme: Some(rythme(r.pourcentage, r.resets_at, now, secs)),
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
        // Vers le compte qui a le plus de marge, s'il en a plus que celui-ci.
        let vers = comptes
            .iter()
            .filter(|o| o.compte != c.compte)
            .map(|o| (o, 100.0 - plus_fort(o, now)))
            .filter(|(_, marge)| *marge > 100.0 - p)
            .max_by(|a, b| {
                a.1.total_cmp(&b.1)
                    .then_with(|| b.0.compte.cmp(&a.0.compte))
            })
            .map(|(o, _)| o.compte.clone());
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
