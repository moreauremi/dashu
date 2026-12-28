//! `/administration` : l'usage de Survol en nombres, pour l'administrateur de
//! l'installation (404 pour tout autre compte). Rien n'est noté pour cette
//! page : elle compte ce que la base garde déjà.
//!
//! Les comptes d'école n'entrent que dans le total des comptes et des agendas :
//! leur usage se lit masqué et arrondi, par école (`ecole::actifs_par_semaine`,
//! convention 8.3). Dans les nombres d'ici, il se retrouverait par soustraction.
//!
//! Anonymat : ni nom, ni adresse, ni numéro, ni User-Agent, ni heure de
//! quelqu'un. Sous [`DETAIL`] comptes, un nombre suivrait une personne : la
//! page n'en donne que le total. Au-dessus, 1 et 2 s'écrivent « moins de 3 »,
//! un type d'appareil porte sur [`SEUIL`] comptes ou plus ([`regrouper`]) et
//! les nombres de sessions sont arrondis : exacts, ils se soustrairaient d'un
//! tableau à l'autre, ou d'un chargement au suivant.

use std::collections::{BTreeMap, HashSet};

use askama::Template;
use axum::extract::State;
use axum::response::Response;

use crate::AppState;
use crate::appli::jetons;
use crate::auth::session::{Ctx, Shell};
use crate::settings::appareils::device_label;
use crate::settings::instance::require_admin;
use crate::time;
use crate::web::{self, AppResult};

/// Sous ce nombre de comptes, un type d'appareil n'est pas montré.
const SEUIL: usize = 3;
/// Sous ce nombre de comptes hors école, pas de détail.
const DETAIL: i64 = 10;
const AUTRES: &str = "Autres";
const JOUR: i64 = 86_400;
/// Une session du web se note au plus toutes les cinq minutes ; l'app iPhone,
/// seulement quand son jeton d'accès finit.
const WEB_ACTIF: i64 = 600;
const APP_ACTIVE: i64 = jetons::ACCES_SECONDES;
/// Jours de la courbe.
const JOURS: i64 = 30;
/// Hauteur d'un jour de 1 ou 2 comptes, toujours la même.
const PETITE_BARRE: i64 = 4;

/// Une session ouverte. `navigateur` : `None` pour l'app iPhone.
struct Ouverte {
    compte: i64,
    appareil: String,
    navigateur: Option<String>,
    vu_le: i64,
}

impl Ouverte {
    fn web(compte: i64, user_agent: &str, vu_le: i64) -> Self {
        let label = device_label(user_agent);
        let (appareil, navigateur) = label
            .split_once(" · ")
            .unwrap_or((label.as_str(), "Navigateur inconnu"));
        Self {
            compte,
            appareil: appareil.into(),
            navigateur: Some(navigateur.into()),
            vu_le,
        }
    }

    fn active(&self, now: i64) -> bool {
        let delai = match self.navigateur {
            Some(_) => WEB_ACTIF,
            None => APP_ACTIVE,
        };
        self.vu_le > now - delai
    }
}

/// Le nombre de sessions par type, par ordre alphabétique puis « Autres », où
/// vont les types de moins de [`SEUIL`] comptes. Si « Autres » reste dessous,
/// le plus petit type montré le rejoint : sinon, total moins types montrés
/// donnerait son nombre. Vide s'il n'y a pas [`SEUIL`] comptes en tout.
fn regrouper<'a>(sessions: impl Iterator<Item = (&'a str, i64)>) -> Vec<(&'a str, usize)> {
    let mut types: BTreeMap<&str, (HashSet<i64>, usize)> = BTreeMap::new();
    for (nom, compte) in sessions {
        let (comptes, n) = types.entry(nom).or_default();
        comptes.insert(compte);
        *n += 1;
    }
    let mut autres: (HashSet<i64>, usize) = Default::default();
    while let Some(nom) = types
        .iter()
        .min_by_key(|(_, (comptes, _))| comptes.len())
        .filter(|(_, (comptes, _))| {
            comptes.len() < SEUIL || (autres.1 > 0 && autres.0.len() < SEUIL)
        })
        .map(|(nom, _)| *nom)
    {
        let (comptes, n) = types.remove(nom).unwrap_or_default();
        autres.0.extend(comptes);
        autres.1 += n;
    }
    let mut montres: Vec<_> = types.into_iter().map(|(nom, (_, n))| (nom, n)).collect();
    if autres.0.len() >= SEUIL {
        montres.push((AUTRES, autres.1));
    }
    montres
}

/// Un nombre à montrer : 1 et 2 ne se distinguent pas.
fn nombre(n: i64) -> String {
    match n {
        1 | 2 => "moins de 3".into(),
        _ => n.to_string(),
    }
}

/// Comme [`nombre`], au multiple de 5 le plus proche.
fn environ(n: usize) -> String {
    match n {
        0 => "0".into(),
        1 | 2 => "moins de 3".into(),
        _ => format!("environ {}", (n + 2) / 5 * 5),
    }
}

/// Une barre de la courbe, dans un dessin de 300 sur 100.
struct Barre {
    date: String,
    comptes: String,
    x: i64,
    hauteur: i64,
}

#[derive(sqlx::FromRow)]
struct Usage {
    nouveaux: i64,
    jour: i64,
    semaine: i64,
    mois: i64,
}

/// Ce qui ne s'affiche qu'à partir de [`DETAIL`] comptes.
struct Detail {
    actives: String,
    comptes_actifs: String,
    /// Web et app iPhone ; `None` si l'un des deux est sous le seuil.
    web_app: Option<(String, String)>,
    notes: String,
    nouveaux: String,
    jour: String,
    semaine: String,
    mois: String,
    barres: Vec<Barre>,
    maximum: String,
    activite: [(&'static str, String); 4],
    appareils: Vec<(String, String)>,
    navigateurs: Vec<(String, String)>,
}

#[derive(Template)]
#[template(path = "administration.html")]
struct Page {
    comptes: i64,
    detail_min: i64,
    detail: Option<Detail>,
    version: &'static str,
    commit: String,
    demarre: String,
    agendas_lus: i64,
    agendas_en_echec: i64,
    signalement: bool,
    shell: Shell,
}

/// `GET /administration`
pub async fn page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    require_admin(&state, &ctx).await?;
    let now = time::now();
    let (comptes, hors_ecole): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE organisation_id IS NULL) FROM users",
    )
    .fetch_one(&state.db)
    .await?;
    let (agendas_lus, agendas_en_echec): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE last_error IS NULL AND last_fetched_at IS NOT NULL),
                count(*) FILTER (WHERE last_error IS NOT NULL)
           FROM calendar_sources",
    )
    .fetch_one(&state.db)
    .await?;
    Ok(web::html(Page {
        comptes,
        detail_min: DETAIL,
        detail: if hors_ecole < DETAIL {
            None
        } else {
            Some(detail(&state, now).await?)
        },
        version: env!("CARGO_PKG_VERSION"),
        commit: env!("DASHU_COMMIT").chars().take(8).collect(),
        demarre: time::ago(state.demarre_le, now),
        agendas_lus,
        agendas_en_echec,
        signalement: state.config.signalement,
        shell: ctx.shell("settings").await?,
    }))
}

async fn detail(state: &AppState, now: i64) -> AppResult<Detail> {
    let db = &state.db;
    let aujourd_hui = now / JOUR;

    let navigateurs: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT d.user_id, d.user_agent, d.last_seen_at
           FROM user_sessions d JOIN sessions s ON s.id = d.session_id
           JOIN users u ON u.id = d.user_id AND u.organisation_id IS NULL
          WHERE datetime(s.expiry_date) > datetime('now')",
    )
    .fetch_all(db)
    .await?;
    let iphones: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT a.user_id, a.vu_le FROM app_autorisations a
           JOIN users u ON u.id = a.user_id AND u.organisation_id IS NULL
          WHERE a.vu_le > ?",
    )
    .bind(now - jetons::SANS_USAGE)
    .fetch_all(db)
    .await?;
    let ouvertes: Vec<Ouverte> = navigateurs
        .iter()
        .map(|(compte, user_agent, vu_le)| Ouverte::web(*compte, user_agent, *vu_le))
        .chain(iphones.into_iter().map(|(compte, vu_le)| Ouverte {
            compte,
            appareil: "App iPhone".into(),
            navigateur: None,
            vu_le,
        }))
        .collect();

    // Les jours d'activité sont des jours UTC (`appareils::noter_jour`).
    let usage: Usage = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE created_at > ?2) AS nouveaux,
                count(*) FILTER (WHERE EXISTS (SELECT 1 FROM activite_jour a
                    WHERE a.user_id = u.id AND a.jour = ?1)) AS jour,
                count(*) FILTER (WHERE EXISTS (SELECT 1 FROM activite_jour a
                    WHERE a.user_id = u.id AND a.jour > ?1 - 7)) AS semaine,
                count(*) FILTER (WHERE EXISTS (SELECT 1 FROM activite_jour a
                    WHERE a.user_id = u.id AND a.jour > ?1 - 30)) AS mois
           FROM users u WHERE u.organisation_id IS NULL",
    )
    .bind(aujourd_hui)
    .bind(now - 7 * JOUR)
    .fetch_one(db)
    .await?;
    let par_jour: BTreeMap<i64, i64> = sqlx::query_as(
        "SELECT a.jour, count(*) FROM activite_jour a
           JOIN users u ON u.id = a.user_id AND u.organisation_id IS NULL
          WHERE a.jour > ? GROUP BY a.jour",
    )
    .bind(aujourd_hui - JOURS)
    .fetch_all(db)
    .await?
    .into_iter()
    .collect();
    // Un espace n'a que des membres de la même école, ou hors école (0052).
    let notes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notes n
           JOIN spaces s ON s.id = n.space_id
           JOIN users u ON u.id = s.user_id AND u.organisation_id IS NULL
          WHERE n.id IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::json!(state.live.open_rooms()).to_string())
    .fetch_one(db)
    .await?;
    let maximum = par_jour.values().copied().max().unwrap_or(0);
    let barres = (0..JOURS)
        .map(|i| {
            let jour = aujourd_hui - JOURS + 1 + i;
            let comptes = par_jour.get(&jour).copied().unwrap_or(0);
            Barre {
                date: time::day_month(time::paris_date(jour * JOUR)),
                comptes: nombre(comptes),
                x: i * 10 + 1,
                hauteur: match comptes {
                    0 => 0,
                    1 | 2 => PETITE_BARRE,
                    _ => (comptes * 100 / maximum).max(PETITE_BARRE),
                },
            }
        })
        .collect();

    let mut activite = [
        ("Maintenant", 0),
        ("Plus tôt aujourd'hui", 0),
        ("Ces 7 derniers jours", 0),
        ("Avant", 0),
    ];
    for s in &ouvertes {
        let rang = if s.active(now) {
            0
        } else if s.vu_le >= aujourd_hui * JOUR {
            1
        } else if s.vu_le >= (aujourd_hui - 6) * JOUR {
            2
        } else {
            3
        };
        activite[rang].1 += 1;
    }
    let actives = || ouvertes.iter().filter(move |s| s.active(now));
    let web_app = regrouper(actives().map(|s| {
        let cote = if s.navigateur.is_some() { "web" } else { "app" };
        (cote, s.compte)
    }));

    let types = |sessions: Vec<(&str, i64)>| {
        regrouper(sessions.into_iter())
            .into_iter()
            .map(|(nom, n)| (nom.to_string(), environ(n)))
            .collect()
    };
    let comptes_actifs: HashSet<i64> = actives().map(|s| s.compte).collect();

    Ok(Detail {
        actives: environ(activite[0].1),
        comptes_actifs: nombre(comptes_actifs.len() as i64),
        web_app: match web_app[..] {
            [("app", app), ("web", web)] => Some((environ(web), environ(app))),
            _ => None,
        },
        notes: nombre(notes),
        nouveaux: nombre(usage.nouveaux),
        jour: nombre(usage.jour),
        semaine: nombre(usage.semaine),
        mois: nombre(usage.mois),
        barres,
        maximum: nombre(maximum),
        activite: activite.map(|(nom, n)| (nom, environ(n))),
        appareils: types(
            ouvertes
                .iter()
                .map(|s| (s.appareil.as_str(), s.compte))
                .collect(),
        ),
        navigateurs: types(
            ouvertes
                .iter()
                .filter_map(|s| Some((s.navigateur.as_deref()?, s.compte)))
                .collect(),
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une session par type et par numéro de compte.
    fn sessions(types: &[(&'static str, std::ops::Range<i64>)]) -> Vec<(&'static str, i64)> {
        types
            .iter()
            .flat_map(|(nom, comptes)| comptes.clone().map(move |c| (*nom, c)))
            .collect()
    }

    #[test]
    fn un_type_de_moins_de_3_comptes_va_dans_autres() {
        let s = sessions(&[
            ("Mac", 0..5),
            ("iPhone", 0..4),
            ("Linux", 0..1),
            ("iPad", 1..3),
        ]);
        // Linux (1) et iPad (2) : trois comptes différents.
        assert_eq!(
            regrouper(s.into_iter()),
            [("Mac", 5), ("iPhone", 4), (AUTRES, 3)]
        );
        // Dix sessions d'un seul compte ne font pas trois comptes.
        let s = sessions(&[("Mac", 0..5), ("iPhone", 0..4)]);
        let un_seul = std::iter::repeat_n(("Linux", 0), 10);
        assert_eq!(
            regrouper(s.into_iter().chain(un_seul)),
            [("Mac", 5), (AUTRES, 14)]
        );
    }

    #[test]
    fn autres_ne_se_retrouve_pas_par_soustraction() {
        // Toutes les tailles de 0 à 5 comptes, pour quatre types.
        for code in 0..6_i64.pow(4) {
            let tailles = [0, 1, 2, 3].map(|i| code / 6_i64.pow(i) % 6);
            let noms = ["Android", "Mac", "Windows", "iPhone"];
            let s: Vec<_> = (0..4)
                .flat_map(|i| (0..tailles[i]).map(move |c| (noms[i], 10 * i as i64 + c)))
                .collect();
            let total = s.len();
            let montres = regrouper(s.into_iter());
            if total < SEUIL {
                assert!(montres.is_empty(), "{tailles:?}");
                continue;
            }
            // Tout est montré, par groupes d'au moins 3 comptes : le total
            // moins les autres lignes redonne une ligne déjà montrée.
            assert_eq!(montres.iter().map(|(_, n)| n).sum::<usize>(), total);
            assert!(montres.iter().all(|(_, n)| *n >= SEUIL), "{tailles:?}");
        }
        assert!(regrouper(std::iter::empty()).is_empty());
    }

    #[test]
    fn un_et_deux_ne_se_distinguent_pas() {
        assert_eq!(
            [0, 1, 2, 3].map(nombre),
            ["0", "moins de 3", "moins de 3", "3"]
        );
        assert_eq!(
            [0, 1, 2, 3, 7, 8, 12].map(environ),
            [
                "0",
                "moins de 3",
                "moins de 3",
                "environ 5",
                "environ 5",
                "environ 10",
                "environ 10"
            ]
        );
        // Un Mac de plus ne se voit pas d'un chargement au suivant.
        assert_eq!(environ(5), environ(6));
    }

    #[test]
    fn une_session_se_lit_sans_garder_le_user_agent() {
        let s = Ouverte::web(1, "Mozilla/5.0 (iPhone) AppleWebKit Safari/604", 1000);
        assert_eq!(s.appareil, "iPhone");
        assert_eq!(s.navigateur.as_deref(), Some("Safari"));
        assert!(s.active(1599) && !s.active(1600));
        let s = Ouverte::web(1, "curl/8", 0);
        assert_eq!(s.appareil, "Appareil inconnu");
        assert_eq!(s.navigateur.as_deref(), Some("Navigateur inconnu"));
    }
}
