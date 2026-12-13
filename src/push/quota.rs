//! L'alerte de bascule sur l'iPhone (SPEC, « Mémoire de Claude », gardien de
//! quota) : la même alerte que le gardien montre dans la conversation, par
//! les notifications de dashu. Elle informe seulement : la bascule reste le
//! geste de Rémi. Touchée, elle ouvre la confirmation « Passer à compteX »
//! quand un compte est conseillé (`/memoire/bascule`), sinon l'onglet Quota.
//!
//! * Appelée par la passe des rappels ([`super::remind`], chaque minute), avec
//!   le quota que le client de la mémoire garde 60 secondes. Sans service
//!   mémoire réglé, ou service injoignable : rien.
//! * Mêmes seuils que le gardien (`QUOTA_ALERTE`, `QUOTA_BASCULE`), sur la
//!   fenêtre de 5 h et sur celle de 7 jours, pour chaque compte.
//! * **Une notification par seuil, compte et fenêtre** : la clé de `push_sent`
//!   est `quota:compte:fenêtre:seuil`, et sa date est la remise à zéro de la
//!   fenêtre. Une clé dont la remise à zéro est à moins d'une demi-fenêtre
//!   d'écart est la même fenêtre (la barre d'état et `get_usage` diffèrent
//!   d'une dizaine de minutes, comme pour `quota::enregistrer`) ; une autre
//!   remise à zéro est une nouvelle fenêtre, donc de nouveau une alerte.
//!   Passer de 95 à 98 % envoie la seconde ; arriver directement à 98 % n'en
//!   envoie qu'une.
//! * **Relevé périmé, rien** : plus vieux que [`PERIME`], il ne dit plus où
//!   en est le compte (une session arrêtée n'envoie plus rien). Une fenêtre
//!   dont la remise à zéro est passée vaut 0 % : pas d'alerte non plus.
//! * Les notifications partent à chaque appareil des comptes administrateurs
//!   (comme les validations), sans réglage : c'est une alerte, pas un rappel.
//!   Un envoi qui n'atteint aucun appareil libère sa clé : réessayé à la
//!   passe suivante.

use chrono::{Datelike, Timelike};

use super::Payload;
use crate::AppState;
use crate::memoire::modele::{
    FENETRE_5H, FENETRE_5H_SECS, FENETRE_7J, FENETRE_7J_SECS, QUOTA_ALERTE, QUOTA_BASCULE,
};
use crate::memoire::quota::{Verdict, nom_fenetre, vers};
use crate::time;

/// Âge au-delà duquel un relevé n'est plus cru, en secondes : 15 minutes
/// (la barre d'état en envoie un par minute tant que la session tourne).
pub const PERIME: i64 = 15 * 60;

/// Une alerte à envoyer.
#[derive(Debug, PartialEq)]
pub struct AQuota {
    pub compte: String,
    /// `FENETRE_5H` ou `FENETRE_7J`.
    pub fenetre: &'static str,
    /// Le seuil franchi, 95 ou 98.
    pub seuil: i64,
    pub pourcentage: f64,
    pub resets_at: i64,
    /// Le compte vers lequel basculer, s'il a plus de marge.
    pub vers: Option<String>,
}

/// Ce qui franchit un seuil dans le verdict, à l'instant `now` : pour chaque
/// compte et chaque fenêtre, le plus haut seuil atteint, relevé frais.
pub fn a_notifier(verdict: &Verdict, now: i64) -> Vec<AQuota> {
    let mut out = Vec::new();
    for c in &verdict.etat.comptes {
        for (fenetre, f) in [(FENETRE_5H, &c.five_hour), (FENETRE_7J, &c.seven_day)] {
            let Some(f) = f else { continue };
            let seuil = if f.pourcentage >= QUOTA_BASCULE {
                QUOTA_BASCULE
            } else if f.pourcentage >= QUOTA_ALERTE {
                QUOTA_ALERTE
            } else {
                continue;
            };
            if f.resets_at <= now || now - f.releve_at > PERIME {
                continue;
            }
            out.push(AQuota {
                compte: c.compte.clone(),
                fenetre,
                seuil: seuil as i64,
                pourcentage: f.pourcentage,
                resets_at: f.resets_at,
                vers: vers(&verdict.etat.comptes, &c.compte, f.pourcentage, now),
            });
        }
    }
    out
}

/// « 19 h 00 », précédé du jour (« lun. 19 h 00 ») si ce n'est pas aujourd'hui
/// : comme le texte du gardien dans la conversation.
fn heure(ts: i64, now: i64) -> String {
    let local = time::paris(ts);
    let mut texte = format!("{} h {:02}", local.hour(), local.minute());
    if time::paris_date(ts) != time::paris_date(now) {
        texte = format!("{} {texte}", time::weekday_short(local.weekday()));
    }
    texte
}

/// Le texte de la notification ; touchée, elle ouvre la confirmation de la
/// bascule vers le compte conseillé, ou l'onglet Quota s'il n'y en a pas.
pub fn payload(a: &AQuota, now: i64) -> Payload {
    let etat = format!(
        "{} à {} % ({})",
        a.compte,
        a.pourcentage.round(),
        nom_fenetre(a.fenetre)
    );
    let reset = format!("remise à zéro à {}", heure(a.resets_at, now));
    let (title, body) = match (a.seuil == QUOTA_BASCULE as i64, &a.vers) {
        (true, Some(v)) => (
            format!("Bascule maintenant vers {v}"),
            format!("{etat}, {reset}"),
        ),
        (true, None) => (
            format!("Bascule maintenant : {etat}"),
            format!("Aucun autre compte n'a de marge, {reset}"),
        ),
        (false, Some(v)) => (
            format!("Quota : {etat}"),
            format!("Bascule conseillée vers {v}, {reset}"),
        ),
        (false, None) => (
            format!("Quota : {etat}"),
            format!("Aucun autre compte n'a de marge, {reset}"),
        ),
    };
    let url = match &a.vers {
        Some(v) if crate::validation::bascule::compte_valide(v) => {
            format!("/memoire/bascule?vers={v}")
        }
        _ => "/memoire/quota".into(),
    };
    Payload {
        title,
        body,
        url,
        // La seconde alerte remplace la première sur l'écran.
        tag: format!("quota-{}-{}", a.compte, a.fenetre),
    }
}

/// Réserve l'alerte : vrai si elle n'était pas déjà partie pour cette
/// fenêtre. `sent_at` porte la remise à zéro, donc la clé vit jusqu'à trois
/// jours après elle (nettoyage de `remind`).
async fn claim(db: &sqlx::SqlitePool, user: i64, a: &AQuota, seuil: i64) -> sqlx::Result<bool> {
    let duree = if a.fenetre == FENETRE_5H {
        FENETRE_5H_SECS
    } else {
        FENETRE_7J_SECS
    };
    let done = sqlx::query(
        "INSERT INTO push_sent (user_id, key, sent_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (user_id, key) DO UPDATE SET sent_at = excluded.sent_at
         WHERE abs(push_sent.sent_at - excluded.sent_at) >= ?4",
    )
    .bind(user)
    .bind(key(a, seuil))
    .bind(a.resets_at)
    .bind(duree / 2)
    .execute(db)
    .await?;
    Ok(done.rows_affected() == 1)
}

fn key(a: &AQuota, seuil: i64) -> String {
    format!("quota:{}:{}:{seuil}", a.compte, a.fenetre)
}

/// Envoie les alertes du verdict aux administrateurs abonnés, une fois chacune.
pub async fn passe(state: &AppState, now: i64, verdict: &Verdict) -> anyhow::Result<()> {
    let alertes = a_notifier(verdict, now);
    if alertes.is_empty() {
        return Ok(());
    }
    let admins: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT u.id FROM users u JOIN push_subscriptions p ON p.user_id = u.id
         WHERE u.is_admin = 1",
    )
    .fetch_all(&state.db)
    .await?;
    for a in &alertes {
        let payload = payload(a, now);
        for &admin in &admins {
            // À 98 %, l'alerte de 95 % est réputée faite (jamais envoyée après).
            if a.seuil == QUOTA_BASCULE as i64 {
                claim(&state.db, admin, a, QUOTA_ALERTE as i64).await?;
            }
            if !claim(&state.db, admin, a, a.seuil).await? {
                continue;
            }
            let sent = super::notify(state, admin, &payload, true)
                .await
                .map_or(0, |report| report.sent);
            if sent == 0 {
                sqlx::query("DELETE FROM push_sent WHERE user_id = ? AND key = ?")
                    .bind(admin)
                    .bind(key(a, a.seuil))
                    .execute(&state.db)
                    .await?;
            }
        }
    }
    Ok(())
}

/// Lit le quota (cache de 60 secondes du client) puis envoie les alertes.
/// Sans service mémoire ou service injoignable : rien.
pub async fn remind(state: &AppState, now: i64) -> anyhow::Result<()> {
    let Some(memoire) = &state.memoire else {
        return Ok(());
    };
    match memoire.quota().await {
        Ok(verdict) => passe(state, now, &verdict).await,
        Err(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memoire::modele::{Fenetre, QuotaCompte, QuotaEtat};

    /// Mardi 15 décembre 2026, 14 h 00 à Paris.
    const NOW: i64 = 1_797_339_600;

    fn fenetre(p: f64, resets_in: i64, age: i64) -> Option<Fenetre> {
        Some(Fenetre {
            pourcentage: p,
            resets_at: NOW + resets_in,
            releve_at: NOW - age,
            rythme: None,
        })
    }

    fn verdict(c1: Option<Fenetre>, c2: Option<Fenetre>, c2_sept: Option<Fenetre>) -> Verdict {
        Verdict {
            etat: QuotaEtat {
                comptes: vec![
                    QuotaCompte {
                        compte: "compte1".into(),
                        five_hour: c1,
                        seven_day: None,
                    },
                    QuotaCompte {
                        compte: "compte2".into(),
                        five_hour: c2,
                        seven_day: c2_sept,
                    },
                ],
                alerte: None,
            },
            ..Verdict::default()
        }
    }

    fn calme() -> Option<Fenetre> {
        fenetre(30.0, 3600, 30)
    }

    #[test]
    fn seuils() {
        for (p, attendu) in [
            (94.9, None),
            (95.0, Some(95)),
            (97.9, Some(95)),
            (98.0, Some(98)),
        ] {
            let a = a_notifier(&verdict(fenetre(p, 3600, 30), calme(), None), NOW);
            assert_eq!(a.first().map(|x| x.seuil), attendu, "{p} %");
        }
    }

    #[test]
    fn compte_conseille_et_fenetre_de_sept_jours() {
        let a = a_notifier(&verdict(fenetre(96.0, 3600, 30), calme(), None), NOW);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].compte, "compte1");
        assert_eq!(a[0].vers.as_deref(), Some("compte2"));
        // Aucun compte n'a plus de marge.
        let a = a_notifier(
            &verdict(fenetre(96.0, 3600, 30), fenetre(97.0, 3600, 30), None),
            NOW,
        );
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].vers, None);
        // La semaine compte aussi.
        let a = a_notifier(&verdict(calme(), calme(), fenetre(99.0, 86_400, 30)), NOW);
        assert_eq!((a[0].fenetre, a[0].seuil), (FENETRE_7J, 98));
        assert_eq!(a[0].vers.as_deref(), Some("compte1"));
    }

    #[test]
    fn releve_perime_ou_fenetre_finie_rien() {
        let vieux = fenetre(99.0, 3600, PERIME + 1);
        assert!(a_notifier(&verdict(vieux, calme(), None), NOW).is_empty());
        let limite = fenetre(99.0, 3600, PERIME);
        assert_eq!(a_notifier(&verdict(limite, calme(), None), NOW).len(), 1);
        let finie = fenetre(99.0, 0, 30);
        assert!(a_notifier(&verdict(finie, calme(), None), NOW).is_empty());
    }

    #[test]
    fn textes_et_heure_de_paris() {
        let a = &a_notifier(&verdict(fenetre(96.4, 3600, 30), calme(), None), NOW)[0];
        let p = payload(a, NOW);
        assert_eq!(p.title, "Quota : compte1 à 96 % (5 h)");
        assert_eq!(
            p.body,
            "Bascule conseillée vers compte2, remise à zéro à 15 h 00"
        );
        assert_eq!(p.url, "/memoire/bascule?vers=compte2");
        let a = &a_notifier(&verdict(fenetre(98.2, 3600, 30), calme(), None), NOW)[0];
        let p = payload(a, NOW);
        assert_eq!(p.title, "Bascule maintenant vers compte2");
        assert_eq!(p.url, "/memoire/bascule?vers=compte2");
        // Aucun compte conseillé : l'onglet Quota.
        let a = &a_notifier(
            &verdict(fenetre(98.2, 3600, 30), fenetre(99.0, 3600, 30), None),
            NOW,
        )[0];
        assert_eq!(payload(a, NOW).url, "/memoire/quota");
        assert_eq!(p.body, "compte1 à 98 % (5 h), remise à zéro à 15 h 00");
        // Un autre jour : le jour court devant l'heure (mercredi 16 à 9 h 05).
        assert_eq!(heure(NOW + 19 * 3600 + 5 * 60, NOW), "mer. 9 h 05");
    }
}
