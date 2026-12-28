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

/// Les élèves venus au moins un jour et, parmi eux, ceux venus au moins
/// [`JOURS_REGULIERS`] jours. Le second nombre se masque dans le premier : leur
/// écart, qui se lit quand les deux sont montrés, ne porte jamais sur moins de
/// [`COHORTE_MINIMUM`] élèves. Sans le premier, pas de second : il dirait
/// lequel des deux motifs a caché le premier.
fn masquer_les_deux(actifs: i64, reguliers: i64, eleves: i64) -> (Option<i64>, Option<i64>) {
    let montre = masquer(actifs, eleves);
    (montre, montre.and_then(|_| masquer(reguliers, actifs)))
}

/// Une semaine finie, telle qu'elle se montre.
#[derive(Debug, PartialEq)]
pub struct Semaine {
    /// « du 14 décembre au 20 décembre ».
    pub dates: String,
    /// Élèves venus au moins un jour.
    pub actifs: Option<i64>,
    /// Élèves venus au moins [`JOURS_REGULIERS`] jours.
    pub reguliers: Option<i64>,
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
            let (actifs, reguliers) = masquer_les_deux(actifs, reguliers, eleves);
            sqlx::query(
                "INSERT OR IGNORE INTO semaines_ecole
                     (organisation_id, lundi, actifs, reguliers, inactifs, microsoft)
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(ecole)
            .bind(debut)
            .bind(actifs)
            .bind(reguliers)
            .bind(masquer(inactifs, anciens))
            .bind(masquer(microsoft, eleves))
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
    type Ligne = (i64, Option<i64>, Option<i64>, Option<i64>, Option<i64>);
    let lignes: Vec<Ligne> = sqlx::query_as(
        "SELECT lundi, actifs, reguliers, inactifs, microsoft FROM semaines_ecole
          WHERE organisation_id = ? ORDER BY lundi DESC",
    )
    .bind(ecole)
    .fetch_all(db)
    .await?;
    let date = |jour: i64| crate::time::day_month(crate::time::paris_date(jour * 86_400));
    Ok(lignes
        .into_iter()
        .map(|(lundi, actifs, reguliers, inactifs, microsoft)| Semaine {
            dates: format!("du {} au {}", date(lundi), date(lundi + 6)),
            actifs,
            reguliers,
            inactifs,
            microsoft,
        })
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
    use super::{masquer, masquer_les_deux};

    #[test]
    fn les_deux_nombres_d_une_semaine_ne_designent_pas_un_petit_groupe() {
        for (actifs, reguliers, attendu) in [
            (20, 0, (Some(20), None)),
            (20, 4, (Some(20), None)),
            (20, 5, (Some(20), Some(5))),
            (20, 7, (Some(20), Some(5))),
            (20, 8, (Some(20), Some(10))),
            // Écart de 5, puis de 4 et de 0.
            (20, 15, (Some(20), Some(15))),
            (20, 16, (Some(20), None)),
            (20, 20, (Some(20), None)),
            // Le premier est caché (4 venus, ou 4 jamais venus) : le second aussi.
            (4, 4, (None, None)),
            (36, 20, (None, None)),
        ] {
            assert_eq!(
                masquer_les_deux(actifs, reguliers, 40),
                attendu,
                "{reguliers} sur {actifs}"
            );
        }
        // Tous les cas d'une promotion : montrés ensemble, aucun groupe sous 5,
        // et deux nombres arrondis qui ne se confondent jamais.
        for actifs in 0..=40 {
            for reguliers in 0..=actifs {
                if let (Some(a), Some(r)) = masquer_les_deux(actifs, reguliers, 40) {
                    let groupes = [40 - actifs, actifs - reguliers, reguliers];
                    assert!(groupes.iter().all(|n| *n >= 5), "{groupes:?}");
                    assert!(a - r >= 5, "{a} et {r}");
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
