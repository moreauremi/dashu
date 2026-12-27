//! Tâches récurrentes (SPEC, « Tâches avancées et rappels », lot 3).
//!
//! Une règle est rangée dans `tasks.repeat` sous une forme courte :
//! `daily`, `weekdays` (lundi à vendredi), `weekly:1,3,5` (jours ISO, 1 =
//! lundi), `monthly:31` (le jour du mois ; le 31 devient le dernier jour des
//! mois courts). Cocher une tâche récurrente la garde cochée et crée la
//! suivante (`spawn_next`), dont l'identifiant va dans `tasks.next_id` : une
//! seconde coche ne refait rien. La décocher retire la suivante si personne
//! n'y a touché (`drop_next`) ; sinon la suivante reste, et le lien aussi.

use chrono::{Datelike, Days, Months, NaiveDate, Weekday};
use sqlx::SqlitePool;

use crate::time;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    Daily,
    Weekdays,
    /// Jours ISO (1 = lundi … 7 = dimanche), triés, sans doublon.
    Weekly(Vec<u32>),
    /// Jour du mois, 1 à 31.
    Monthly(u32),
}

impl Rule {
    /// Lit la forme rangée en base ; `None` si elle n'a pas de sens.
    pub fn parse(raw: &str) -> Option<Rule> {
        match raw {
            "daily" => Some(Rule::Daily),
            "weekdays" => Some(Rule::Weekdays),
            _ => {
                if let Some(days) = raw.strip_prefix("weekly:") {
                    let mut list: Vec<u32> = Vec::new();
                    for day in days.split(',') {
                        let day: u32 = day.parse().ok()?;
                        if !(1..=7).contains(&day) {
                            return None;
                        }
                        list.push(day);
                    }
                    list.sort_unstable();
                    list.dedup();
                    (!list.is_empty()).then_some(Rule::Weekly(list))
                } else {
                    let day: u32 = raw.strip_prefix("monthly:")?.parse().ok()?;
                    (1..=31).contains(&day).then_some(Rule::Monthly(day))
                }
            }
        }
    }

    /// La forme rangée en base.
    pub fn store(&self) -> String {
        match self {
            Rule::Daily => "daily".into(),
            Rule::Weekdays => "weekdays".into(),
            Rule::Weekly(days) => format!(
                "weekly:{}",
                days.iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Rule::Monthly(day) => format!("monthly:{day}"),
        }
    }

    /// « chaque jour », « en semaine », « lun., jeu. », « le 31 du mois ».
    pub fn label(&self) -> String {
        match self {
            Rule::Daily => "chaque jour".into(),
            Rule::Weekdays => "en semaine".into(),
            Rule::Weekly(days) if days.len() == 1 => {
                format!("chaque {}", time::weekday(weekday_of(days[0])))
            }
            Rule::Weekly(days) => days
                .iter()
                .map(|d| time::weekday_short(weekday_of(*d)))
                .collect::<Vec<_>>()
                .join(", "),
            Rule::Monthly(1) => "le 1er du mois".into(),
            Rule::Monthly(day) => format!("le {day} du mois"),
        }
    }

    /// Le premier jour de la règle strictement après `base`.
    pub fn next_after(&self, base: NaiveDate) -> NaiveDate {
        let tomorrow = base + Days::new(1);
        match self {
            Rule::Daily => tomorrow,
            Rule::Weekdays => (0..7)
                .map(|n| tomorrow + Days::new(n))
                .find(|d| d.weekday().number_from_monday() <= 5)
                .unwrap_or(tomorrow),
            Rule::Weekly(days) => (0..7)
                .map(|n| tomorrow + Days::new(n))
                .find(|d| days.contains(&d.weekday().number_from_monday()))
                .unwrap_or(tomorrow),
            Rule::Monthly(day) => {
                let first = base.with_day(1).unwrap_or(base);
                (0..2)
                    .filter_map(|n| first.checked_add_months(Months::new(n)))
                    .map(|month| clamp_day(month, *day))
                    .find(|d| *d > base)
                    .unwrap_or(tomorrow)
            }
        }
    }
}

fn weekday_of(iso: u32) -> Weekday {
    match iso {
        1 => Weekday::Mon,
        2 => Weekday::Tue,
        3 => Weekday::Wed,
        4 => Weekday::Thu,
        5 => Weekday::Fri,
        6 => Weekday::Sat,
        _ => Weekday::Sun,
    }
}

/// Le jour `day` du mois de `month` (son premier jour), ou son dernier jour
/// si le mois est plus court.
fn clamp_day(month: NaiveDate, day: u32) -> NaiveDate {
    (1..=day)
        .rev()
        .find_map(|d| month.with_day(d))
        .unwrap_or(month)
}

/// Une saisie (formulaire ou API) en règle. `kind` : vide (pas de
/// répétition), `daily`, `weekdays`, `weekly`, `monthly`, ou déjà la forme
/// rangée (`weekly:1,3`, `monthly:15`). Chaque semaine sans jour choisi :
/// le jour de `anchor` ; chaque mois : le jour de `anchor` (l'échéance de la
/// tâche, sinon aujourd'hui).
pub fn from_input(kind: &str, days: &[u32], anchor: NaiveDate) -> Result<Option<Rule>, String> {
    let kind = kind.trim();
    let rule = match kind {
        "" | "none" => return Ok(None),
        "daily" => Rule::Daily,
        "weekdays" => Rule::Weekdays,
        "weekly" => {
            let mut list: Vec<u32> = days.iter().copied().filter(|d| (1..=7).contains(d)).collect();
            if list.is_empty() {
                list.push(anchor.weekday().number_from_monday());
            }
            list.sort_unstable();
            list.dedup();
            Rule::Weekly(list)
        }
        "monthly" => Rule::Monthly(anchor.day()),
        other => Rule::parse(other).ok_or_else(|| {
            "Répétition inconnue : daily, weekdays, weekly (ou weekly:1,3,5), monthly (ou monthly:15)."
                .to_string()
        })?,
    };
    Ok(Some(rule))
}

/// Après qu'une tâche est cochée : crée la suivante, si la tâche se répète
/// et n'en a pas déjà une. La suivante reprend titre, espace, note,
/// priorité, heure et règle, et les sous-tâches décochées.
pub(crate) async fn spawn_next(db: &SqlitePool, id: i64) -> sqlx::Result<()> {
    // Verrou d'écriture dès l'ouverture : la transaction lit avant d'écrire, une
    // écriture arrivée entre-temps la ferait échouer (« database is locked »).
    let mut tx = crate::files::quota::begin(db).await?;
    let Some(task) = sqlx::query!(
        r#"SELECT user_id, space_id, title, note, priority, due_date, due_time, repeat, next_id
           FROM tasks WHERE id = ? AND done = 1"#,
        id
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(());
    };
    let Some(rule) = task.repeat.as_deref().and_then(Rule::parse) else {
        return Ok(());
    };
    if task.next_id.is_some() {
        return Ok(());
    }
    let now = time::now();
    let base = task
        .due_date
        .as_deref()
        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        .unwrap_or_else(|| time::paris_date(now));
    let due = rule.next_after(base).format("%Y-%m-%d").to_string();
    let next = sqlx::query!(
        "INSERT INTO tasks (user_id, space_id, title, note, priority, due_date, due_time, repeat, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        task.user_id,
        task.space_id,
        task.title,
        task.note,
        task.priority,
        due,
        task.due_time,
        task.repeat,
        now
    )
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    sqlx::query!(
        "INSERT INTO task_items (task_id, title, done, position)
         SELECT ?, title, 0, position FROM task_items WHERE task_id = ? ORDER BY position, id",
        next,
        id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!("UPDATE tasks SET next_id = ? WHERE id = ?", next, id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}

/// Après qu'une tâche est décochée : retire la suivante si personne n'y a
/// touché (ni cochée, ni commencée, ni modifiée, sous-tâches comprises).
/// Une suivante modifiée reste, et le lien avec : recocher ne la double pas.
pub(crate) async fn drop_next(db: &SqlitePool, id: i64) -> sqlx::Result<()> {
    let mut tx = crate::files::quota::begin(db).await?;
    let Some(pair) = sqlx::query!(
        r#"SELECT o.repeat, o.due_date, n.id AS "next!: i64", n.created_at AS next_created,
                  n.due_date AS next_due,
                  (n.done = 0 AND n.doing = 0 AND n.title = o.title AND n.note = o.note
                   AND n.priority = o.priority AND n.space_id = o.space_id
                   AND n.due_time IS o.due_time AND n.repeat IS o.repeat) AS "same!: bool"
           FROM tasks o JOIN tasks n ON n.id = o.next_id
           WHERE o.id = ? AND o.done = 0"#,
        id
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(());
    };
    // L'échéance prévue : après celle de la tâche, ou après le jour où la
    // suivante a été créée si la tâche n'en avait pas.
    let expected = pair.repeat.as_deref().and_then(Rule::parse).map(|rule| {
        let base = pair
            .due_date
            .as_deref()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
            .unwrap_or_else(|| time::paris_date(pair.next_created));
        rule.next_after(base).format("%Y-%m-%d").to_string()
    });
    let items_same = sqlx::query_scalar!(
        r#"SELECT (
             (SELECT group_concat(title, char(10)) FROM (SELECT title FROM task_items WHERE task_id = ?1 ORDER BY position, id))
             IS (SELECT group_concat(title, char(10)) FROM (SELECT title FROM task_items WHERE task_id = ?2 ORDER BY position, id))
           ) AND NOT EXISTS (SELECT 1 FROM task_items WHERE task_id = ?2 AND done = 1) AS "same!: bool""#,
        id,
        pair.next
    )
    .fetch_one(&mut *tx)
    .await?;
    // Commencée au Minuteur, ou déjà suivie d'une autre : quelqu'un y a touché.
    let servie: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM tasks WHERE id = ?1 AND next_id IS NOT NULL)
             OR EXISTS (SELECT 1 FROM minuteur_seances WHERE task_id = ?1)",
    )
    .bind(pair.next)
    .fetch_one(&mut *tx)
    .await?;
    if pair.same && items_same && !servie && expected.is_some() && pair.next_due == expected {
        sqlx::query!("DELETE FROM tasks WHERE id = ?", pair.next)
            .execute(&mut *tx)
            .await?;
        sqlx::query!("UPDATE tasks SET next_id = NULL WHERE id = ?", id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn prochaines_dates() {
        // 4 décembre 2026 : un vendredi.
        assert_eq!(Rule::Daily.next_after(d("2026-12-04")), d("2026-12-05"));
        assert_eq!(Rule::Weekdays.next_after(d("2026-12-04")), d("2026-12-07"));
        assert_eq!(Rule::Weekdays.next_after(d("2026-12-07")), d("2026-12-08"));
        let mon_wed = Rule::Weekly(vec![1, 3]);
        assert_eq!(mon_wed.next_after(d("2026-12-04")), d("2026-12-07"));
        assert_eq!(mon_wed.next_after(d("2026-12-07")), d("2026-12-09"));
        assert_eq!(
            Rule::Weekly(vec![5]).next_after(d("2026-12-04")),
            d("2026-12-11")
        );
        // Fin de mois : le 31 devient le dernier jour des mois courts, puis
        // revient au 31.
        let end = Rule::Monthly(31);
        assert_eq!(end.next_after(d("2027-01-31")), d("2027-02-28"));
        assert_eq!(end.next_after(d("2027-02-28")), d("2027-03-31"));
        assert_eq!(end.next_after(d("2028-01-31")), d("2028-02-29"));
        assert_eq!(end.next_after(d("2026-04-30")), d("2026-05-31"));
        assert_eq!(
            Rule::Monthly(15).next_after(d("2026-12-04")),
            d("2026-12-15")
        );
        assert_eq!(
            Rule::Monthly(15).next_after(d("2026-12-15")),
            d("2027-01-15")
        );
        assert_eq!(
            Rule::Monthly(30).next_after(d("2027-01-30")),
            d("2027-02-28")
        );
    }

    #[test]
    fn formes_rangees_et_saisies() {
        for raw in ["daily", "weekdays", "weekly:1,3,5", "monthly:31"] {
            assert_eq!(Rule::parse(raw).unwrap().store(), raw);
        }
        assert_eq!(Rule::parse("weekly:3,1,3"), Some(Rule::Weekly(vec![1, 3])));
        for bad in [
            "weekly:",
            "weekly:8",
            "weekly:0",
            "monthly:0",
            "monthly:32",
            "yearly",
        ] {
            assert_eq!(Rule::parse(bad), None, "{bad}");
        }
        let friday = d("2026-12-04");
        assert_eq!(from_input("", &[], friday), Ok(None));
        assert_eq!(
            from_input("weekly", &[], friday),
            Ok(Some(Rule::Weekly(vec![5])))
        );
        assert_eq!(
            from_input("weekly", &[2, 9], friday),
            Ok(Some(Rule::Weekly(vec![2])))
        );
        assert_eq!(
            from_input("monthly", &[], friday),
            Ok(Some(Rule::Monthly(4)))
        );
        assert_eq!(
            from_input("monthly:31", &[], friday),
            Ok(Some(Rule::Monthly(31)))
        );
        assert!(from_input("yearly", &[], friday).is_err());
        assert_eq!(Rule::Weekly(vec![1, 4]).label(), "lun., jeu.");
        assert_eq!(Rule::Weekly(vec![3]).label(), "chaque mercredi");
        assert_eq!(Rule::Monthly(1).label(), "le 1er du mois");
    }
}
