//! Le journal en Markdown : fonctions pures (testées à part), sans base ni
//! réseau. Le même corps sert au fichier `.md` et au PDF (par le service de
//! conversion, voir `journal::export_pdf`).

use chrono::NaiveDate;

use super::Jour;
use crate::notes::export::md_text;
use crate::time;

/// Pied de l'export : le journal est personnel.
const PIED: &str = "*Document personnel, ne pas diffuser sans relecture.*";

/// Les jours remplis, un titre par jour (date et lieu) puis ses trois
/// champs, tous échappés par [`md_text`]. Sans jour : une ligne qui le dit.
pub fn corps(jours: &[Jour]) -> String {
    let mut out = String::new();
    if jours.is_empty() {
        out.push_str("Aucun jour noté sur cette période.\n\n");
    }
    for j in jours {
        let titre = match NaiveDate::parse_from_str(&j.jour, "%Y-%m-%d") {
            Ok(date) => time::date_long(date),
            Err(_) => md_text(&j.jour),
        };
        out.push_str(&format!("## {titre} ({})\n\n", j.lieu_libelle()));
        for (nom, texte) in [
            ("Ce que j'ai fait", &j.missions),
            ("Ce que j'ai appris", &j.appris),
            ("Ce qui a coincé", &j.difficultes),
        ] {
            if !texte.is_empty() {
                out.push_str(&format!("### {nom}\n\n{}\n\n", md_text(texte)));
            }
        }
    }
    out.push_str(PIED);
    out.push('\n');
    out
}

/// Le fichier `.md` : un titre, la période, puis [`corps`].
pub fn markdown(jours: &[Jour], du: NaiveDate, au: NaiveDate) -> String {
    format!(
        "# Journal d'alternance\n\nDu {} au {}.\n\n{}",
        time::date_long(du),
        time::date_long(au),
        corps(jours)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jour(texte: &str) -> Jour {
        Jour {
            jour: "2026-12-15".into(),
            lieu: "ecole".into(),
            missions: texte.into(),
            appris: String::new(),
            difficultes: "Rien".into(),
        }
    }

    #[test]
    fn structure_et_champs_vides() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        let md = markdown(&[jour("Paramétré un module")], d, d);
        assert!(md.starts_with("# Journal d'alternance\n\nDu mardi 15 décembre 2026"));
        assert!(md.contains(
            "## mardi 15 décembre 2026 (École)\n\n### Ce que j'ai fait\n\nParamétré un module"
        ));
        assert!(md.contains("### Ce qui a coincé\n\nRien"));
        // Un champ vide n'a pas de titre.
        assert!(!md.contains("Ce que j'ai appris"));
        assert!(md.trim_end().ends_with("sans relecture.*"));
        assert!(markdown(&[], d, d).contains("Aucun jour noté"));
    }

    #[test]
    fn le_texte_ne_casse_pas_la_structure() {
        let md = corps(&[jour(
            "| * _ \\ # [\nsuite\n\n```{=typst}\n#read(\"/etc/passwd\")\n```",
        )]);
        // Un seul titre de jour, jamais un bloc brut ni un titre venu du texte.
        assert_eq!(
            md.matches("\n## ").count() + md.starts_with("## ") as usize,
            1
        );
        assert!(!md.contains("```") && !md.contains("{=typst"), "{md}");
        assert!(!md.contains("\n#read") && md.contains("\\#read"), "{md}");
    }
}
