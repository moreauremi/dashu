//! « Gérer l'école » : la page de l'administrateur d'une école (spec v3, O1, G10,
//! C11), en lecture seule.
//!
//! Elle ne parle que de l'école de l'administrateur, lue sur la ligne du compte
//! que `Ctx` recharge à chaque requête (jamais l'adresse ni un formulaire), et
//! ne rend que des nombres, des dates et le motif des signalements qu'on lui a
//! transmis : ni adresse, ni nom d'élève (G23), ni contenu.
//! Pour tout autre compte, 404 (pas 403 : la page n'existe pas pour lui).

use askama::Template;
use axum::extract::State;
use axum::response::Response;

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::web::{self, AppError, AppResult};

/// Sous ce nombre de comptes, aucun total d'activité n'est donné (C11).
const COHORTE_MINIMUM: i64 = 5;
/// Jours sans connexion après lesquels un compte compte comme inactif.
const INACTIF_JOURS: i64 = 30;
/// Les totaux d'activité sont arrondis à ce pas (C11).
const PAS: i64 = 5;
/// Semaines montrées sur la page, et rattrapées par [`figer_semaines`].
const SEMAINES: i64 = 4;
/// Jours d'une même semaine du second nombre (convention, 8.1 b).
const JOURS_REGULIERS: i64 = 3;

/// Garde de la page : l'organisation de l'administrateur d'école, sinon 404.
/// `org_admin` ne va jamais sans organisation (spec v3, O1) : sans elle, 404 aussi.
pub fn require_org_admin(ctx: &Ctx) -> AppResult<i64> {
    match ctx.user.organisation_id {
        Some(id) if ctx.user.org_admin => Ok(id),
        _ => Err(AppError::NotFound),
    }
}

/// Le nombre à montrer pour `n` comptes parmi `cohorte` (C11, convention 8.3) :
/// rien si `n` ou le reste (`cohorte − n`) porte sur moins de
/// [`COHORTE_MINIMUM`] comptes, sinon `n` arrondi à [`PAS`].
pub fn masquer(n: i64, cohorte: i64) -> Option<i64> {
    if n < COHORTE_MINIMUM || cohorte - n < COHORTE_MINIMUM {
        return None;
    }
    Some((n + PAS / 2) / PAS * PAS)
}

/// Un total d'élèves venus, tel qu'il se montre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Venus {
    /// Arrondi à [`PAS`].
    Environ(i64),
    /// Presque tous : un minimum, qui vaut pour [`COHORTE_MINIMUM`] nombres
    /// possibles. Il ne dit ni combien manquent, ni si quelqu'un manque.
    OuPlus(i64),
}

impl std::fmt::Display for Venus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Environ(n) => write!(f, "environ {n}"),
            Self::OuPlus(n) => write!(f, "{n} ou plus"),
        }
    }
}

impl Venus {
    fn lire(n: Option<i64>, ou_plus: bool) -> Option<Self> {
        n.map(if ou_plus { Self::OuPlus } else { Self::Environ })
    }

    /// Ce que garde la base : le nombre, et s'il est un minimum.
    fn ecrire(venus: Option<Self>) -> (Option<i64>, bool) {
        match venus {
            Some(Self::Environ(n)) => (Some(n), false),
            Some(Self::OuPlus(n)) => (Some(n), true),
            None => (None, false),
        }
    }
}

/// `n` élèves venus parmi `cohorte` : comme [`masquer`], mais un succès se voit.
/// Quand moins de [`COHORTE_MINIMUM`] élèves manquent, un minimum, le même qu'il
/// en manque quatre ou aucun.
fn venus(n: i64, cohorte: i64) -> Option<Venus> {
    if let Some(n) = masquer(n, cohorte) {
        return Some(Venus::Environ(n));
    }
    let presque_tous = cohorte - COHORTE_MINIMUM + 1;
    let minimum = presque_tous / PAS * PAS;
    (n >= presque_tous && minimum >= COHORTE_MINIMUM).then_some(Venus::OuPlus(minimum))
}

/// Les élèves venus au moins un jour et, parmi eux, ceux venus au moins
/// [`JOURS_REGULIERS`] jours. Le second nombre se masque dans le premier : leur
/// écart ne désigne jamais un groupe de moins de [`COHORTE_MINIMUM`] élèves.
/// Sans le premier, pas de second.
fn venus_les_deux(actifs: i64, reguliers: i64, eleves: i64) -> (Option<Venus>, Option<Venus>) {
    let montre = venus(actifs, eleves);
    (montre, montre.and_then(|_| venus(reguliers, actifs)))
}

/// Une semaine finie, telle qu'elle se montre.
#[derive(Debug, PartialEq)]
pub struct Semaine {
    /// « du 14 décembre au 20 décembre ».
    pub dates: String,
    /// Élèves venus au moins un jour.
    pub actifs: Option<Venus>,
    /// Élèves venus au moins [`JOURS_REGULIERS`] jours.
    pub reguliers: Option<Venus>,
    /// Élèves sans activité depuis [`INACTIF_JOURS`] jours à la fin de la semaine.
    pub inactifs: Option<i64>,
    /// Élèves dont le compte est relié à Microsoft.
    pub microsoft: Option<i64>,
}

/// Fige les dernières semaines finies de chaque école ouverte (ménage de toutes
/// les heures) : les nombres de [`Semaine`], parmi les comptes ouverts avant la
/// fin de la semaine (pour les inactifs, depuis [`INACTIF_JOURS`] jours ou
/// plus), masqués. Une semaine déjà écrite ne change plus : recalculée, elle
/// dirait d'une visite à l'autre si un élève parti entre-temps venait souvent.
///
/// Une semaine va du lundi au dimanche en jours UTC (`activite_jour`) : elle se
/// fige donc le lundi après 1 h à Paris, 2 h en été. Un serveur éteint à ce
/// moment rattrape jusqu'à [`SEMAINES`] semaines.
pub async fn figer_semaines(db: &sqlx::SqlitePool, now: i64) -> sqlx::Result<()> {
    let jour = now / 86_400;
    // Le jour 0 (1er janvier 1970) est un jeudi.
    let lundi = jour - (jour + 3) % 7;
    let ecoles: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM organisations WHERE closed_at IS NULL")
            .fetch_all(db)
            .await?;
    for ecole in ecoles {
        for n in 1..=SEMAINES {
            let debut = lundi - 7 * n;
            let (eleves, actifs, reguliers, anciens, inactifs, microsoft): (
                i64,
                i64,
                i64,
                i64,
                i64,
                i64,
            ) = sqlx::query_as(
                "SELECT count(*), coalesce(sum(jours >= 1), 0), coalesce(sum(jours >= ?3), 0),
                        coalesce(sum(ancien), 0), coalesce(sum(ancien AND NOT vu), 0),
                        coalesce(sum(relie), 0)
                   FROM (SELECT (SELECT count(*) FROM activite_jour a
                                  WHERE a.user_id = u.id AND a.jour BETWEEN ?1 AND ?1 + 6) AS jours,
                                u.created_at <= (?1 + 7 - ?4) * 86400 AS ancien,
                                EXISTS (SELECT 1 FROM activite_jour a WHERE a.user_id = u.id
                                           AND a.jour BETWEEN ?1 + 7 - ?4 AND ?1 + 6) AS vu,
                                u.entra_oid IS NOT NULL AS relie
                           FROM users u
                          WHERE u.organisation_id = ?2 AND u.org_admin = 0
                            AND u.created_at < (?1 + 7) * 86400)",
            )
            .bind(debut)
            .bind(ecole)
            .bind(JOURS_REGULIERS)
            .bind(INACTIF_JOURS)
            .fetch_one(db)
            .await?;
            let (actifs, reguliers) = venus_les_deux(actifs, reguliers, eleves);
            let (actifs, actifs_ou_plus) = Venus::ecrire(actifs);
            let (reguliers, reguliers_ou_plus) = Venus::ecrire(reguliers);
            sqlx::query(
                "INSERT OR IGNORE INTO semaines_ecole
                     (organisation_id, lundi, actifs, reguliers, inactifs, microsoft,
                      actifs_ou_plus, reguliers_ou_plus)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(ecole)
            .bind(debut)
            .bind(actifs)
            .bind(reguliers)
            .bind(masquer(inactifs, anciens))
            .bind(masquer(microsoft, eleves))
            .bind(actifs_ou_plus)
            .bind(reguliers_ou_plus)
            .execute(db)
            .await?;
        }
    }
    // La même durée que les jours d'activité : la première des douze semaines
    // de mesure est encore là au bilan final, 88 jours après son lundi.
    sqlx::query("DELETE FROM semaines_ecole WHERE lundi < ?")
        .bind(jour - crate::organisations::ACTIVITE_JOURS)
        .execute(db)
        .await?;
    Ok(())
}

/// Les semaines figées d'une école, la plus récente d'abord. La semaine en cours
/// n'y est pas : relue chaque jour, elle dirait qui vient d'ouvrir Survol.
pub async fn actifs_par_semaine(db: &sqlx::SqlitePool, ecole: i64) -> sqlx::Result<Vec<Semaine>> {
    type Ligne = (
        i64,
        Option<i64>,
        bool,
        Option<i64>,
        bool,
        Option<i64>,
        Option<i64>,
    );
    let lignes: Vec<Ligne> = sqlx::query_as(
        "SELECT lundi, actifs, actifs_ou_plus, reguliers, reguliers_ou_plus, inactifs, microsoft
           FROM semaines_ecole
          WHERE organisation_id = ? ORDER BY lundi DESC",
    )
    .bind(ecole)
    .fetch_all(db)
    .await?;
    let date = |jour: i64| crate::time::day_month(crate::time::paris_date(jour * 86_400));
    Ok(lignes
        .into_iter()
        .map(
            |(lundi, actifs, actifs_plus, reguliers, reguliers_plus, inactifs, microsoft)| {
                Semaine {
                    dates: format!("du {} au {}", date(lundi), date(lundi + 6)),
                    actifs: Venus::lire(actifs, actifs_plus),
                    reguliers: Venus::lire(reguliers, reguliers_plus),
                    inactifs,
                    microsoft,
                }
            },
        )
        .collect())
}

/// Le lien d'inscription actif : seule son empreinte est gardée, son adresse
/// n'est donc pas relisible ici (elle se redonne par la console).
struct LienActif {
    jusqu_au: String,
    par_jour: i64,
}

#[derive(Template)]
#[template(path = "ecole/page.html")]
struct EcolePage {
    shell: Shell,
    nom: String,
    pris: i64,
    max: i64,
    microsoft: bool,
    microsoft_seul: bool,
    comptes_microsoft: Option<i64>,
    liens: Vec<LienActif>,
    inactifs: Option<i64>,
    inactif_jours: i64,
    semaines: Vec<Semaine>,
    /// Aucune semaine ne se montre : une seule phrase au lieu de quatre.
    semaines_cachees: bool,
    signalements: Vec<crate::signalements::Transmis>,
}

/// `GET /ecole`
pub async fn page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let ecole = require_org_admin(&ctx)?;
    let now = crate::time::now();
    let (pris, max) = crate::organisations::places(&state.db, ecole).await?;
    let (nom, microsoft, microsoft_seul): (String, bool, bool) = sqlx::query_as(
        "SELECT nom, entra_tid IS NOT NULL, microsoft_seul FROM organisations WHERE id = ?",
    )
    .bind(ecole)
    .fetch_one(&state.db)
    .await?;
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT l.expires_at, l.max_par_jour
           FROM organisation_liens l
          WHERE l.organisation_id = ? AND l.revoked_at IS NULL AND l.expires_at > ?
          ORDER BY l.id",
    )
    .bind(ecole)
    .bind(now)
    .fetch_all(&state.db)
    .await?;
    let liens = rows
        .into_iter()
        .map(|(fin, par_jour)| LienActif {
            jusqu_au: crate::time::date_long(crate::time::paris_date(fin)),
            par_jour,
        })
        .collect();
    let mut semaines = actifs_par_semaine(&state.db, ecole).await?;
    semaines.truncate(SEMAINES as usize);
    Ok(web::html(EcolePage {
        nom,
        pris,
        max,
        microsoft,
        microsoft_seul,
        comptes_microsoft: semaines.first().and_then(|s| s.microsoft),
        liens,
        inactifs: semaines.first().and_then(|s| s.inactifs),
        inactif_jours: INACTIF_JOURS,
        semaines_cachees: semaines.iter().all(|s| s.actifs.is_none()),
        semaines,
        signalements: crate::signalements::transmis(&state.db, ecole, ctx.user.id).await?,
        shell: ctx.shell("settings").await?,
    }))
}

#[cfg(test)]
mod tests {
    use super::Venus::{Environ, OuPlus};
    use super::{masquer, venus, venus_les_deux};

    #[test]
    fn les_deux_nombres_d_une_semaine_ne_designent_pas_un_petit_groupe() {
        for (actifs, reguliers, attendu) in [
            (20, 0, (Some(Environ(20)), None)),
            (20, 4, (Some(Environ(20)), None)),
            (20, 5, (Some(Environ(20)), Some(Environ(5)))),
            (20, 7, (Some(Environ(20)), Some(Environ(5)))),
            (20, 8, (Some(Environ(20)), Some(Environ(10)))),
            // Écart de 5, puis de 4 et de 0.
            (20, 15, (Some(Environ(20)), Some(Environ(15)))),
            (20, 16, (Some(Environ(20)), Some(OuPlus(15)))),
            (20, 20, (Some(Environ(20)), Some(OuPlus(15)))),
            // 4 venus : rien. 4 jamais venus, ou aucun : le même minimum.
            (4, 4, (None, None)),
            (36, 20, (Some(OuPlus(35)), Some(Environ(20)))),
            (40, 40, (Some(OuPlus(35)), Some(OuPlus(35)))),
        ] {
            assert_eq!(
                venus_les_deux(actifs, reguliers, 40),
                attendu,
                "{reguliers} sur {actifs}"
            );
        }
        // Toutes les promotions : un arrondi laisse 5 élèves de chaque côté, et
        // un minimum vaut pour 5 nombres possibles, sans jamais mentir.
        for cohorte in 0..=60 {
            for n in 0..=cohorte {
                match venus(n, cohorte) {
                    Some(Environ(_)) => assert!(n >= 5 && cohorte - n >= 5),
                    Some(OuPlus(m)) => {
                        assert!(m >= 5 && m <= n, "{n} sur {cohorte} : {m}");
                        let pareils = (0..=cohorte)
                            .filter(|k| venus(*k, cohorte) == Some(OuPlus(m)))
                            .count();
                        assert_eq!(pareils, 5, "{n} sur {cohorte}");
                    }
                    None => assert!(n < 5 || cohorte < 9, "{n} sur {cohorte}"),
                }
            }
        }
    }

    #[test]
    fn le_masquage_suit_c11_et_la_convention_8_3() {
        // Ni n, ni le reste, sur moins de 5 comptes.
        for (n, cohorte) in [
            (3, 100),
            (4, 6),
            (5, 6),
            (5, 9),
            (0, 40),
            (40, 40),
            (96, 100),
        ] {
            assert_eq!(masquer(n, cohorte), None, "{n} sur {cohorte}");
        }
        assert_eq!(masquer(5, 10), Some(5));
        assert_eq!(masquer(37, 100), Some(35));
        assert_eq!(masquer(38, 100), Some(40));
        assert_eq!(masquer(95, 100), Some(95));
    }
}
