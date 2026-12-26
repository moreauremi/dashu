//! Les tâches datées dans l'Agenda : la bande « À rendre » du Jour et de la
//! Semaine, et les jours marqués du Mois. Une tâche n'a pas de durée : elle
//! n'entre pas dans la grille des heures.

use chrono::NaiveDate;
use sqlx::SqlitePool;

use crate::auth::session::Ctx;
use crate::time;
use crate::web::AppResult;

/// Tâches montrées par jour en Semaine : au-delà, le Jour dit le reste.
pub const PAR_JOUR: usize = 3;

pub struct Tache {
    pub id: i64,
    pub title: String,
    /// Le jour de son échéance, même passé.
    pub jour: NaiveDate,
    /// « 14:00 », vide sans heure.
    pub heure: String,
    pub faite: bool,
    /// Couleur de son espace.
    pub couleur: String,
    /// Son espace dans la vue d'ensemble, vide pour l'espace affiché (comme [`super::view::EventRow::tag`]).
    pub tag: String,
}

/// Un jour de la bande.
pub struct Jour {
    pub iso: String,
    /// « mardi 10 novembre », pour les lecteurs d'écran.
    pub label: String,
    pub taches: Vec<Tache>,
    /// Combien d'autres, montrées par le Jour.
    pub reste: usize,
}

pub struct Bande {
    pub jours: Vec<Jour>,
    /// Cette page : on y revient après une coche.
    pub ici: String,
    /// Jeton du formulaire de chaque case, envoyé tel quel sans JavaScript.
    pub csrf: String,
}

/// Les tâches à rendre du `premier` au `dernier` jour, avec les règles de la
/// page Tâches : l'espace ouvert ou, depuis Perso, tous sauf les archivés et
/// la corbeille ; aucune si le module est coupé. Les faites en sont : la bande les barre.
pub async fn entre(
    db: &SqlitePool,
    ctx: &Ctx,
    premier: NaiveDate,
    dernier: NaiveDate,
) -> AppResult<Vec<Tache>> {
    if ctx.tools.is_cut("tasks") {
        return Ok(Vec::new());
    }
    type Ligne = (i64, String, String, String, bool, i64);
    let lignes: Vec<Ligne> = sqlx::query_as(
        r#"SELECT id, title, due_date, COALESCE(due_time, ''), done, space_id
           FROM tasks
           WHERE due_date BETWEEN ?3 AND ?4
             AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
             AND (?2 IS NULL AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2)
           ORDER BY due_date, due_time IS NULL, due_time, id"#,
    )
    .bind(ctx.user.id)
    .bind(ctx.scope(false))
    .bind(premier.format("%Y-%m-%d").to_string())
    .bind(dernier.format("%Y-%m-%d").to_string())
    .fetch_all(db)
    .await?;
    Ok(lignes
        .into_iter()
        .filter_map(|(id, title, due, heure, faite, espace)| {
            Some(Tache {
                id,
                title,
                jour: NaiveDate::parse_from_str(&due, "%Y-%m-%d").ok()?,
                heure,
                faite,
                couleur: ctx.space_by_id(espace)?.color.clone(),
                tag: ctx.tag_of(espace).map(|t| t.name).unwrap_or_default(),
            })
        })
        .collect())
}

/// La bande des jours affichés, `au_plus` tâches par jour ; `None` si aucun n'en
/// a. Une tâche faite ne prend jamais la place d'une tâche à faire, sauf `garde`, qu'on vient de
/// cocher : elle garde la sienne, pour se décocher. L'ordre reste celui des heures.
pub fn bande(
    dates: &[NaiveDate],
    taches: Vec<Tache>,
    au_plus: usize,
    garde: Option<i64>,
    ici: String,
    csrf: String,
) -> Option<Bande> {
    let passe_apres = |t: &Tache| t.faite && Some(t.id) != garde;
    let mut jours: Vec<Jour> = dates
        .iter()
        .map(|date| Jour {
            iso: date.format("%Y-%m-%d").to_string(),
            label: time::weekday_day_month(*date),
            taches: Vec::new(),
            reste: 0,
        })
        .collect();
    for tache in taches {
        // Un jour hors de la page : le week-end d'une semaine de cinq jours.
        let Some(i) = dates.iter().position(|date| *date == tache.jour) else {
            continue;
        };
        jours[i].taches.push(tache);
    }
    for jour in &mut jours {
        let total = jour.taches.len();
        let mut a_faire = au_plus;
        let mut faites =
            au_plus.saturating_sub(jour.taches.iter().filter(|t| !passe_apres(t)).count());
        jour.taches.retain(|t| {
            let places = if passe_apres(t) {
                &mut faites
            } else {
                &mut a_faire
            };
            let montree = *places > 0;
            *places -= usize::from(montree);
            montree
        });
        jour.reste = total - jour.taches.len();
    }
    jours
        .iter()
        .any(|j| !j.taches.is_empty())
        .then_some(Bande { jours, ici, csrf })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn tache(id: i64, jour: NaiveDate) -> Tache {
        Tache {
            id,
            title: format!("Tâche {id}"),
            jour,
            heure: String::new(),
            faite: false,
            couleur: "blue".into(),
            tag: String::new(),
        }
    }

    #[test]
    fn trois_par_jour_puis_le_reste() {
        let jour = |d| NaiveDate::from_ymd_opt(2026, 11, d).unwrap();
        let bande = |dates: &[NaiveDate], taches, au_plus| {
            super::bande(
                dates,
                taches,
                au_plus,
                Some(2),
                String::new(),
                String::new(),
            )
        };
        let semaine = [jour(9), jour(10)];
        let cinq = || (1..=5).map(|id| tache(id, jour(10))).collect::<Vec<_>>();
        let b = bande(&semaine, cinq(), PAR_JOUR).unwrap();
        let ids: Vec<_> = b.jours[1].taches.iter().map(|t| t.id).collect();
        assert_eq!((ids, b.jours[1].reste), (vec![1, 2, 3], 2));
        assert!(b.jours[0].taches.is_empty() && b.jours[0].reste == 0);
        // Le Jour les montre toutes ; un autre jour n'a pas de bande.
        let b = bande(&[jour(10)], cinq(), usize::MAX).unwrap();
        assert_eq!((b.jours[0].taches.len(), b.jours[0].reste), (5, 0));
        assert!(bande(&[jour(11)], cinq(), usize::MAX).is_none());

        // Celles à faire d'abord, sans changer l'ordre ; les faites prennent les places libres.
        let montrees = |faites: &[i64]| {
            let mut taches = cinq();
            for t in &mut taches {
                t.faite = faites.contains(&t.id);
            }
            let b = bande(&[jour(10)], taches, PAR_JOUR).unwrap();
            assert_eq!(b.jours[0].reste, 2);
            b.jours[0].taches.iter().map(|t| t.id).collect::<Vec<_>>()
        };
        assert_eq!(montrees(&[1, 3]), [2, 4, 5]);
        assert_eq!(montrees(&[1, 3, 4]), [1, 2, 5]);
        assert_eq!(montrees(&[1, 2, 3, 4, 5]), [1, 2, 3]);
        // La 2 vient d'être cochée : elle garde sa place.
        assert_eq!(montrees(&[2]), [1, 2, 3]);
    }
}
