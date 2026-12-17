//! Le gardien de quota.
//!
//! La barre d'état de chaque session Claude envoie un relevé par fenêtre
//! (5 heures, 7 jours) : pourcentage consommé et date de remise à zéro. Le
//! service garde le dernier relevé par compte et par fenêtre, et en tire un
//! verdict :
//!
//! * **alerte** à 95 % (« Prépare-toi ») et à 98 % (« Limite proche ») ;
//!   une fenêtre dont la remise à zéro est passée est reportée à la
//!   prochaine et compte pour 0 % ;
//! * **rythme** : la part écoulée de la fenêtre (`modele::rythme`), par
//!   compte.
//!
//! Depuis le 16 décembre 2026, un seul compte Claude : le relevé garde son
//! étiquette de compte (les clients l'envoient), sans comparaison entre
//! comptes. Le gardien prévient, c'est tout.
//! Calculs purs (`verdict`, à dates fixées dans les tests), stockage à part.

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::modele::{
    Alerte, COMPTES_MAX, FENETRE_5H, FENETRE_5H_SECS, FENETRE_7J, FENETRE_7J_SECS, Fenetre,
    NIVEAU_LIMITE, NIVEAU_PREPARER, QUOTA_ALERTE, QUOTA_LIMITE, QuotaCompte, QuotaEtat,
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

/// Le verdict du gardien : l'état (DTO `QuotaEtat`, champs à plat). Les
/// champs d'un service plus ancien (`cumul`, `conseille`) sont ignorés.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    #[serde(flatten)]
    pub etat: QuotaEtat,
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
        let limite = p >= QUOTA_LIMITE;
        let etat = format!("{} à {} % ({})", c.compte, p.round(), nom_fenetre(fenetre));
        Alerte {
            niveau: if limite {
                NIVEAU_LIMITE
            } else {
                NIVEAU_PREPARER
            }
            .into(),
            compte: c.compte.clone(),
            fenetre: fenetre.into(),
            message: if limite {
                format!(
                    "Limite proche : {etat}. Finis l'étape en cours, puis attends la remise à zéro."
                )
            } else {
                format!("Prépare-toi : {etat}.")
            },
        }
    });

    Verdict {
        etat: QuotaEtat { comptes, alerte },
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
    if let Some(a) = &v.etat.alerte {
        out.push_str(&format!(". ALERTE : {}", a.message));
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
    fn alertes_a_95_et_98() {
        let v = verdict(&[rel("compte1", FENETRE_5H, 96.0, NOW + 3600)], NOW);
        let a = v.etat.alerte.clone().unwrap();
        assert_eq!(a.niveau, NIVEAU_PREPARER);
        assert_eq!(a.message, "Prépare-toi : compte1 à 96 % (5 h).");
        let v = verdict(&[rel("compte1", FENETRE_7J, 98.4, NOW + 3600)], NOW);
        let a = v.etat.alerte.clone().unwrap();
        assert_eq!(
            (a.niveau.as_str(), a.fenetre.as_str()),
            (NIVEAU_LIMITE, FENETRE_7J)
        );
        assert!(
            a.message
                .starts_with("Limite proche : compte1 à 98 % (7 j)."),
            "{}",
            a.message
        );
        let l = ligne(&v, NOW);
        assert!(l.contains(". ALERTE : Limite proche"), "{l}");
        // Un service plus ancien envoie encore `cumul` et `conseille` : ignorés.
        let ancien: Verdict =
            serde_json::from_str(r#"{"comptes":[],"alerte":null,"conseille":"compte1"}"#).unwrap();
        assert_eq!(ancien, Verdict::default());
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
            GardeComptes::depuis_texte(Some("perso, ecole,Mauvais,a@b")),
            Some(vec!["perso".to_string(), "ecole".to_string()])
        );
    }
}
