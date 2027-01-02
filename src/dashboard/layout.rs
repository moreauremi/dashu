//! Disposition du dashboard : les widgets d'un espace, dans l'ordre, chacun
//! avec sa taille en cases de la grille bento (largeur 1 à 4 colonnes,
//! hauteur 1 à 4 rangées). La grille comble elle-même les trous
//! (`grid-auto-flow: dense`) : l'ordre et les tailles suffisent.
//!
//! Enregistrée dans `spaces.dashboard` sous une forme courte et lisible,
//! « courses:2x2,tasks:2x2,notes:2x1 ». NULL : la disposition par défaut. Le
//! téléphone a la sienne, `spaces.dashboard_tel` (NULL : « Aujourd'hui »).
//!
//! Dans un espace partagé, chacun a les siennes : celles du propriétaire sont
//! sur l'espace, celles d'un membre sur sa ligne de `space_members` (mêmes
//! colonnes). Un membre qui n'a rien réglé voit celle de l'espace sur
//! ordinateur, et « Aujourd'hui » sur téléphone.

use sqlx::SqlitePool;

use crate::web::AppResult;

/// Un type de widget : un par outil.
pub struct Kind {
    /// Identifiant, aussi dans l'adresse du fragment : `/widgets/{key}`.
    pub key: &'static str,
    pub title: &'static str,
    /// Outil auquel il appartient, affiché dans le catalogue.
    pub tool: &'static str,
    /// Identifiant (registre) du module dont il montre les données ; `None`
    /// s'il n'en dépend pas. Un module coupé retire ses widgets.
    pub module: Option<&'static str>,
    pub icon: &'static str,
    /// Hauteur minimale en rangées : 1 pour presque tous, 2 pour le Calendrier
    /// (une rangée ne montre qu'une ligne d'heure).
    pub min_h: u8,
    /// Lien de l'en-tête de la carte : (adresse, texte).
    pub link: Option<(&'static str, &'static str)>,
}

pub const KINDS: [Kind; 12] = [
    Kind {
        key: "calendar",
        title: "Calendrier",
        tool: "Agenda",
        module: Some("calendar"),
        icon: "calendar",
        min_h: 2,
        link: Some(("/calendar", "Agenda")),
    },
    Kind {
        key: "courses",
        title: "Prochain événement",
        tool: "Agenda",
        module: Some("calendar"),
        icon: "clock",
        min_h: 1,
        link: Some(("/calendar", "Agenda")),
    },
    Kind {
        key: "tasks",
        title: "Tâches du jour",
        tool: "Tâches",
        module: Some("tasks"),
        icon: "tasks",
        min_h: 1,
        link: None,
    },
    Kind {
        key: "tasks-overview",
        title: "Tâches, vue d'ensemble",
        tool: "Tâches",
        module: Some("tasks"),
        icon: "tasks",
        min_h: 1,
        link: Some(("/tasks", "Tâches")),
    },
    Kind {
        key: "notes",
        title: "Dernières notes",
        tool: "Notes",
        module: Some("notes"),
        icon: "notes",
        min_h: 1,
        link: Some((crate::notes::LISTE, "Voir dans Fichiers")),
    },
    Kind {
        key: "files",
        title: "Fichiers récents",
        tool: "Fichiers",
        module: Some("files"),
        icon: "files",
        min_h: 1,
        link: Some(("/files", "Tous les fichiers")),
    },
    Kind {
        key: "shares",
        title: "Partages actifs",
        tool: "Fichiers",
        module: Some("files"),
        icon: "link",
        min_h: 1,
        link: Some(("/files", "Tous les fichiers")),
    },
    Kind {
        key: "quick-note",
        title: "Note rapide",
        tool: "Notes",
        module: Some("notes"),
        icon: "pencil",
        min_h: 1,
        link: Some((crate::notes::LISTE, "Voir dans Fichiers")),
    },
    Kind {
        key: "settings",
        title: "Réglages rapides",
        tool: "Réglages",
        module: None,
        icon: "settings",
        min_h: 1,
        link: Some(("/settings", "Réglages")),
    },
    // Conversions : module Outils (la page où mène le lien) ; absent sans
    // service de conversions (voir [`hidden`]). `/jobs` est rattaché à Fichiers
    // pour ses routes, mais ce widget ne passe pas par elles.
    Kind {
        key: "conversions",
        title: "Conversions",
        tool: "Convertir",
        module: Some("tools"),
        icon: "convert",
        min_h: 1,
        link: Some(("/tools", "Convertir")),
    },
    // Module Portfolio : seulement pour l'administrateur, pilote réglé
    // (voir [`hidden`]).
    Kind {
        key: "portfolio",
        title: "Portfolio",
        tool: "Portfolio",
        module: None,
        icon: "link",
        min_h: 1,
        link: Some((crate::portfolio::PAGE, "Synthèses")),
    },
    // Dans `DEFAULT` depuis que le rail dit la journée (24 décembre 2026).
    Kind {
        key: "month",
        title: "Mois",
        tool: "Agenda",
        module: Some("calendar"),
        icon: "calendar",
        min_h: 1,
        link: Some(("/calendar", "Agenda")),
    },
];

/// Tailles proposées d'un clic : (lettre, nom, largeur, hauteur). Entre les
/// deux, la poignée du coin donne n'importe quelle taille de la grille.
pub const SIZES: [(&str, &str, u8, u8); 3] = [
    ("S", "Petit", 1, 1),
    ("M", "Moyen", 2, 1),
    ("L", "Grand", 2, 2),
];

/// Colonnes et rangées qu'un widget peut couvrir au plus.
pub const MAX_SPAN: u8 = 4;

/// Disposition d'un espace qui n'a jamais été réglée : reprendre ses notes, le
/// mois, les fichiers, une note rapide. Le jour même est dans le rail
/// ([`super::jour::rail`]) : agenda et tâches ne le répètent pas ici.
pub const DEFAULT: &str = "notes:2x2,month:2x2,files:2x1,quick-note:2x1";

/// Disposition des espaces créés depuis le 26 décembre 2026 : sans « Note rapide », que le
/// bouton de l'Accueil fait déjà. `DEFAULT` ne change pas : NULL, en base, reste lu comme
/// elle, et un compte qui n'a rien réglé garde son bloc. Écrite à la création de l'espace
/// ([`poser_la_neuve`]) ; une grille ainsi posée n'est pas « réglée » (voir `page`).
pub const NEUVE: &str = "notes:2x2,month:2x2,files:4x1";

/// Pose [`NEUVE`] sur l'espace `slug` qui vient d'être créé pour ce compte.
pub async fn poser_la_neuve(db: &SqlitePool, user_id: i64, slug: &str) -> AppResult<()> {
    sqlx::query(
        "UPDATE spaces SET dashboard = ?1 WHERE user_id = ?2 AND slug = ?3 AND dashboard IS NULL",
    )
    .bind(NEUVE)
    .bind(user_id)
    .bind(slug)
    .execute(db)
    .await?;
    Ok(())
}

#[derive(Clone, Copy)]
pub struct Widget {
    pub kind: &'static Kind,
    pub w: u8,
    pub h: u8,
}

impl Widget {
    /// Vrai si la taille correspond à l'une des tailles d'un clic.
    pub fn is_size(&self, w: &u8, h: &u8) -> bool {
        self.w == *w && self.h == *h
    }
}

impl Kind {
    /// Hauteur ramenée au minimum du widget : le rendu clampe, une taille
    /// plus petite déjà enregistrée n'est pas réécrite en base.
    pub fn clamp_h(&self, h: u8) -> u8 {
        h.max(self.min_h)
    }
}

pub fn kind(key: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.key == key)
}

/// Lit une disposition. Refuse un type inconnu, un widget en double ou une
/// taille hors de la grille.
pub fn parse(text: &str) -> Result<Vec<Widget>, String> {
    let mut widgets: Vec<Widget> = Vec::new();
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (key, size) = part
            .split_once(':')
            .ok_or_else(|| format!("widget mal écrit : « {part} »"))?;
        let kind = kind(key).ok_or_else(|| format!("widget inconnu : « {key} »"))?;
        if widgets.iter().any(|w| w.kind.key == key) {
            return Err(format!("widget en double : « {key} »"));
        }
        let (w, h) = size
            .split_once('x')
            .and_then(|(w, h)| Some((w.parse::<u8>().ok()?, h.parse::<u8>().ok()?)))
            .filter(|&(w, h)| (1..=MAX_SPAN).contains(&w) && (1..=MAX_SPAN).contains(&h))
            .ok_or_else(|| format!("taille impossible pour « {key} » : « {size} »"))?;
        widgets.push(Widget {
            kind,
            w,
            h: kind.clamp_h(h),
        });
    }
    Ok(widgets)
}

pub fn encode(widgets: &[Widget]) -> String {
    widgets
        .iter()
        .map(|w| format!("{}:{}x{}", w.kind.key, w.w, w.h))
        .collect::<Vec<_>>()
        .join(",")
}

/// Types de widgets des modules que ce compte a coupés (Réglages › Modules).
pub async fn cut_kinds(db: &SqlitePool, user_id: i64) -> AppResult<Vec<&'static str>> {
    let cut = crate::registry::cut(db, user_id).await?;
    Ok(KINDS
        .iter()
        .filter(|k| k.module.is_some_and(|m| cut.contains(&m)))
        .map(|k| k.key)
        .collect())
}

/// Types de widgets que ce compte ne peut pas avoir : Fichiers si les
/// fichiers ne sont pas activés, Conversions sans service de conversion, Portfolio hors de l'administrateur ou sans
/// pilote réglé, et ceux d'un module qu'il a coupé. Ni affichés, ni proposés.
pub async fn hidden(state: &crate::AppState, user_id: i64) -> AppResult<Vec<&'static str>> {
    let mut hidden = cut_kinds(&state.db, user_id).await?;
    if state.config.files.is_none() {
        hidden.push("files");
        hidden.push("shares");
    }
    if state.config.work_dir.is_none() {
        hidden.push("conversions");
    }
    if crate::portfolio::for_user(state, user_id).await?.is_none() {
        hidden.push("portfolio");
    }
    Ok(hidden)
}

/// Disposition de ce compte dans l'espace, sans les widgets `hidden` (voir
/// [`hidden`]).
pub async fn load(
    db: &SqlitePool,
    user_id: i64,
    space_id: i64,
    hidden: &[&str],
) -> AppResult<Vec<Widget>> {
    Ok(load_all(db, user_id, space_id)
        .await?
        .into_iter()
        .filter(|w| !hidden.contains(&w.kind.key))
        .collect())
}

/// Disposition de ce compte sur ordinateur, avec tous ses widgets.
async fn load_all(db: &SqlitePool, user_id: i64, space_id: i64) -> AppResult<Vec<Widget>> {
    Ok(reglee(db, user_id, space_id)
        .await?
        .unwrap_or_else(par_defaut))
}

pub fn par_defaut() -> Vec<Widget> {
    parse(DEFAULT).expect("disposition par défaut valide")
}

/// La disposition enregistrée que ce compte voit sur ordinateur (la sienne, ou
/// celle de l'espace pour un membre) ; `None` : celle par défaut.
pub async fn reglee(
    db: &SqlitePool,
    user_id: i64,
    space_id: i64,
) -> AppResult<Option<Vec<Widget>>> {
    let saved = sqlx::query_scalar::<_, Option<String>>(
        "SELECT coalesce(m.dashboard, s.dashboard) FROM spaces s
           LEFT JOIN space_members m ON m.space_id = s.id AND m.user_id = ?
          WHERE s.id = ?",
    )
    .bind(user_id)
    .bind(space_id)
    .fetch_optional(db)
    .await?
    .flatten();
    // Une disposition illisible (écrite à la main dans la base ?) ne doit pas
    // casser la page d'accueil : on revient à celle par défaut.
    // Un membre revenu à la disposition par défaut l'a en toutes lettres (voir [`save`]).
    Ok(saved
        .filter(|text| text != DEFAULT)
        .and_then(|text| parse(&text).ok()))
}

/// L'écran dont on lit ou règle la disposition : chacun a la sienne.
#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ecran {
    #[default]
    Ordi,
    Tel,
}

impl Ecran {
    pub fn cle(self) -> &'static str {
        match self {
            Self::Ordi => "ordi",
            Self::Tel => "tel",
        }
    }
}

/// La disposition que ce compte a réglée pour le téléphone ; `None` :
/// « Aujourd'hui ». Un membre n'hérite jamais de celle du propriétaire.
pub async fn du_telephone(
    db: &SqlitePool,
    user_id: i64,
    space_id: i64,
) -> AppResult<Option<Vec<Widget>>> {
    let text: Option<String> = sqlx::query_scalar(
        "SELECT CASE WHEN s.user_id = ?1 THEN s.dashboard_tel ELSE m.dashboard_tel END
           FROM spaces s
           LEFT JOIN space_members m ON m.space_id = s.id AND m.user_id = ?1
          WHERE s.id = ?2",
    )
    .bind(user_id)
    .bind(space_id)
    .fetch_one(db)
    .await?;
    Ok(text.and_then(|text| parse(&text).ok()))
}

/// Tous les widgets de cet écran. Un téléphone jamais réglé part d'une copie
/// de l'ordinateur.
pub async fn load_ecran(
    db: &SqlitePool,
    user_id: i64,
    space_id: i64,
    ecran: Ecran,
) -> AppResult<Vec<Widget>> {
    if ecran == Ecran::Tel
        && let Some(widgets) = du_telephone(db, user_id, space_id).await?
    {
        return Ok(widgets);
    }
    load_all(db, user_id, space_id).await
}

/// Enregistre la disposition de ce compte dans cet espace, pour cet écran :
/// sur l'espace pour son propriétaire, sur sa ligne pour un membre. `None`
/// revient à celle d'un espace neuf (ordinateur, [`NEUVE`]) ou à « Aujourd'hui »
/// (téléphone).
pub async fn save(
    db: &SqlitePool,
    user_id: i64,
    space_id: i64,
    ecran: Ecran,
    widgets: Option<&[Widget]>,
) -> AppResult<()> {
    // Ordinateur : « par défaut » est la disposition d'un espace neuf, écrite en toutes
    // lettres (chez un membre, NULL suit la disposition de l'espace).
    let text = match (widgets, ecran) {
        (Some(widgets), _) => Some(encode(widgets)),
        (None, Ecran::Ordi) => Some(NEUVE.to_string()),
        (None, Ecran::Tel) => None,
    };
    let du_membre = text.clone();
    let (espace, membre) = match ecran {
        Ecran::Ordi => (
            "UPDATE spaces SET dashboard = ?1 WHERE id = ?2 AND user_id = ?3
                AND id IN (SELECT space_id FROM space_access WHERE user_id = ?3)",
            "UPDATE space_members SET dashboard = ?1 WHERE space_id = ?2 AND user_id = ?3
                AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?3)",
        ),
        Ecran::Tel => (
            "UPDATE spaces SET dashboard_tel = ?1 WHERE id = ?2 AND user_id = ?3
                AND id IN (SELECT space_id FROM space_access WHERE user_id = ?3)",
            "UPDATE space_members SET dashboard_tel = ?1 WHERE space_id = ?2 AND user_id = ?3
                AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?3)",
        ),
    };
    // Un compte est propriétaire ou membre : une seule des deux écrit.
    for (sql, text) in [(espace, text), (membre, du_membre)] {
        sqlx::query(sql)
            .bind(text)
            .bind(space_id)
            .bind(user_id)
            .execute(db)
            .await?;
    }
    Ok(())
}

/// Taille demandée à un fragment de widget (`/widgets/notes?w=2&h=1`).
/// Absente : la taille d'avant le dashboard modulaire.
#[derive(serde::Deserialize, Default)]
pub struct SizeQuery {
    w: Option<u8>,
    h: Option<u8>,
    /// Empreinte de ce que le widget affiche déjà (widget « Conversions »).
    pub v: Option<u64>,
}

impl SizeQuery {
    /// (largeur, hauteur), ramenées dans la grille ; `None` sans paramètres.
    pub fn get(&self) -> Option<(u8, u8)> {
        match (self.w, self.h) {
            (Some(w), Some(h)) => Some((w.clamp(1, MAX_SPAN), h.clamp(1, MAX_SPAN))),
            _ => None,
        }
    }

    /// Nombre d'éléments de liste qui tiennent dans le widget : `per_row`
    /// selon la hauteur (1 à 4 rangées), un seul pour un petit carré,
    /// `legacy` sans taille.
    pub fn items(&self, per_row: [i64; 4], legacy: i64) -> i64 {
        match self.get() {
            None => legacy,
            Some((1, 1)) => 1,
            Some((_, h)) => per_row[usize::from(h - 1)],
        }
    }

    /// Petit carré (1 × 1) : le widget se résume.
    pub fn compact(&self) -> bool {
        self.get() == Some((1, 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lecture_et_ecriture() {
        let widgets = parse(" courses:2x2, notes:1x3 ,").unwrap();
        assert_eq!(encode(&widgets), "courses:2x2,notes:1x3");
        assert!(parse("").unwrap().is_empty());
        assert_eq!(encode(&par_defaut()), DEFAULT);
        assert_eq!(encode(&parse(NEUVE).unwrap()), NEUVE);
    }

    #[test]
    fn le_calendrier_ne_descend_pas_sous_deux_rangees() {
        // Le rendu lit 1x1 comme 1x2 ; la base n'est écrite qu'à l'enregistrement.
        let widgets = parse("calendar:1x1,notes:1x1").unwrap();
        assert_eq!(encode(&widgets), "calendar:1x2,notes:1x1");
        assert_eq!(kind("calendar").unwrap().clamp_h(1), 2);
        assert_eq!(kind("calendar").unwrap().clamp_h(3), 3);
        assert_eq!(kind("tasks").unwrap().clamp_h(1), 1);
    }

    #[test]
    fn refus() {
        for bad in [
            "meteo:1x1",
            "notes:2x2,notes:1x1",
            "notes:0x1",
            "notes:5x1",
            "notes:2",
            "notes",
            "notes:axb",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
