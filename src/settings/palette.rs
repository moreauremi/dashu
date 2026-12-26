//! Les six thèmes (Réglages › Personnaliser), chacun en clair et en sombre.
//! Leurs couleurs sont des jetons, écrits une fois dans `static/css/app.css`
//! (« Les autres thèmes ») ; ici, la liste permise et le choix du compte.
//! « Clair ou sombre » est un autre réglage (`super::set_theme`).

use axum::extract::State;
use axum::response::Response;
use serde::Deserialize;

use crate::AppState;
use crate::auth::session::Ctx;
use crate::web::{AppError, AppResult, see_other};

pub struct Palette {
    pub cle: &'static str,
    pub nom: &'static str,
    /// Barre d'état de l'app, en clair et en sombre, avant qu'`app.js` ne la
    /// reprenne du CSS : le fond du téléphone (Atelier : `--surface`).
    barre: (&'static str, &'static str),
}

const fn palette(
    cle: &'static str,
    nom: &'static str,
    clair: &'static str,
    sombre: &'static str,
) -> Palette {
    Palette {
        cle,
        nom,
        barre: (clair, sombre),
    }
}

/// Dans l'ordre des vignettes ; le premier est celui d'office.
pub static PALETTES: [Palette; 6] = [
    palette("atelier", "Atelier", "#f3f1ec", "#131312"),
    palette("nuit", "Nuit", "#ecf2fa", "#061740"),
    palette("foret", "Forêt", "#f1f1e5", "#01210f"),
    palette("prune", "Prune", "#fbe3ed", "#370c27"),
    palette("peche", "Pêche", "#ffe3d2", "#402316"),
    palette("lagon", "Lagon", "#cdf2f1", "#03353a"),
];

impl Palette {
    /// Le thème enregistré ; Atelier s'il est inconnu de cette version.
    pub fn du_compte(cle: &str) -> &'static Self {
        trouver(cle).unwrap_or(&PALETTES[0])
    }

    /// `data-palette` de la page : rien pour Atelier, qui est le CSS de base.
    pub fn attribut(&self) -> Option<&'static str> {
        (self.cle != PALETTES[0].cle).then_some(self.cle)
    }

    /// `theme-color` pour un système clair et pour un système sombre ; `theme`
    /// (`light`, `dark` ou vide) l'impose.
    pub fn barre(&self, theme: &str) -> (&'static str, &'static str) {
        let (clair, sombre) = self.barre;
        match theme {
            "light" => (clair, clair),
            "dark" => (sombre, sombre),
            _ => (clair, sombre),
        }
    }
}

fn trouver(cle: &str) -> Option<&'static Palette> {
    PALETTES.iter().find(|p| p.cle == cle)
}

/// Enregistre le thème sur le compte.
pub(crate) async fn store(db: &sqlx::SqlitePool, user: i64, palette: &Palette) -> AppResult<()> {
    sqlx::query!(
        "UPDATE users SET palette = ? WHERE id = ?",
        palette.cle,
        user
    )
    .execute(db)
    .await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct PaletteForm {
    palette: String,
}

/// `POST /settings/palette` : le thème, enregistré au toucher.
pub async fn set_palette(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<PaletteForm>,
) -> AppResult<Response> {
    let palette =
        trouver(&form.palette).ok_or_else(|| AppError::BadRequest("Thème inconnu.".into()))?;
    store(&state.db, ctx.user.id, palette).await?;
    Ok(see_other(super::display::PERSONNALISER))
}

/// Les contrastes de chaque thème (WCAG AA), sur les valeurs mêmes du CSS.
#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    const CSS: &str = include_str!("../../static/css/app.css");
    const ESPACES: [&str; 6] = ["orange", "blue", "green", "violet", "rose", "teal"];
    type Rvb = [f64; 3];

    fn rvb(hex: &str) -> Rvb {
        assert!(hex.len() == 7 && hex.starts_with('#'), "{hex}");
        [1, 3, 5].map(|i| f64::from(u8::from_str_radix(&hex[i..i + 2], 16).unwrap()))
    }

    fn melange(a: Rvb, part: f64, b: Rvb) -> Rvb {
        [0, 1, 2].map(|i| part * a[i] + (1.0 - part) * b[i])
    }

    fn contraste(a: Rvb, b: Rvb) -> f64 {
        let lum = |c: Rvb| {
            let [r, v, b] = c.map(|x| {
                let x = x / 255.0;
                if x <= 0.03928 {
                    x / 12.92
                } else {
                    ((x + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * v + 0.0722 * b
        };
        let (a, b) = (lum(a) + 0.05, lum(b) + 0.05);
        (a / b).max(b / a)
    }

    /// Les jetons « light-dark(#clair, #sombre) » du bloc d'un thème.
    fn jetons(cle: &str, mode: usize) -> HashMap<&'static str, Rvb> {
        let debut = CSS
            .find(&format!("[data-palette=\"{cle}\"] {{"))
            .unwrap_or_else(|| panic!("{cle} : pas de bloc dans app.css"));
        let bloc = &CSS[debut..][..CSS[debut..].find('}').unwrap()];
        bloc.lines()
            .filter_map(|ligne| {
                let (nom, valeur) = ligne.trim().strip_prefix("--")?.split_once(": ")?;
                let paire = valeur.strip_prefix("light-dark(")?.strip_suffix(");")?;
                let hex = paire.split(", ").nth(mode)?;
                hex.starts_with('#').then(|| (nom, rvb(hex)))
            })
            .collect()
    }

    /// Les couples (texte ou dessin, fonds, seuil) d'un thème dans un mode.
    fn a_tenir(cle: &str, mode: usize) -> Vec<(&'static str, Rvb, Vec<Rvb>, f64)> {
        let j = jetons(cle, mode);
        let c = |nom: &str| *j.get(nom).unwrap_or_else(|| panic!("{cle} : --{nom}"));
        let mut fonds = ["bg", "surface", "surface-2", "group", "elev", "tel-bg"]
            .map(c)
            .to_vec();
        fonds.extend(j.get("cote"));
        // « En cours » : la couleur du thème, ou (Atelier) celle de l'espace à 15 %.
        let cartes = j.get("now").map_or_else(
            || ESPACES.map(|e| melange(c(e), 0.15, c("surface"))).to_vec(),
            |&now| vec![now],
        );
        let part = if mode == 0 { 0.72 } else { 0.7 };
        let verres = ["tel-bg", "group"].map(|fond| melange(c("glass-solid"), part, c(fond)));
        let partout = [&fonds[..], &cartes, &verres].concat();
        let mut liste = vec![
            ("text", c("text"), partout.clone(), 4.5),
            ("text-2", c("text-2"), partout.clone(), 4.5),
            ("text-3", c("text-3"), fonds.clone(), 4.5),
            (
                "contour des champs",
                c("field-border"),
                ["bg", "surface", "group", "tel-bg"].map(c).to_vec(),
                3.0,
            ),
        ];
        // Écrites seulement dans les thèmes où celles d'Atelier ne tiennent pas.
        for alerte in ["danger", "warn"] {
            let couleur = j.get(alerte).copied();
            let couleur = couleur.unwrap_or_else(|| jetons("atelier", mode)[alerte]);
            // Et sur sa pastille (« en retard » dans Tâches) : 12 % d'elle-même sur la carte.
            let pastille = melange(couleur, 0.12, c("surface"));
            let mut sous_alerte = [&fonds[..], &[pastille]].concat();
            if alerte == "danger" {
                // « Supprimer », dans la feuille « … » du téléphone.
                sous_alerte.extend([c("glass-solid")]);
            }
            liste.extend([(alerte, couleur, sous_alerte, 4.5)]);
        }
        // Atelier : l'espace teinte sa propre carte, et le bouton est l'encre.
        let themes = j.contains_key("now");
        let sous_espace = if themes {
            partout
        } else {
            [&fonds[..], &verres].concat()
        };
        liste.extend(ESPACES.map(|e| (e, c(e), sous_espace.clone(), 4.5)));
        if themes {
            let autour = [&cartes[..], &["bg", "surface", "group", "tel-bg"].map(c)].concat();
            liste.extend([
                ("texte du bouton", c("btn-texte"), vec![c("btn")], 4.5),
                ("bouton", c("btn"), autour, 3.0),
                ("courbe", c("courbe"), vec![c("bg"), c("tel-bg")], 3.0),
            ]);
        }
        liste
    }

    #[test]
    fn chaque_theme_tient_les_contrastes() {
        assert!((contraste([0.0; 3], [255.0; 3]) - 21.0).abs() < 0.01);
        assert!((contraste(rvb("#767676"), [255.0; 3]) - 4.54).abs() < 0.01);
        for p in &PALETTES {
            for (mode, en) in ["clair", "sombre"].into_iter().enumerate() {
                for (quoi, couleur, fonds, seuil) in a_tenir(p.cle, mode) {
                    for fond in fonds {
                        let vu = contraste(couleur, fond);
                        assert!(vu >= seuil, "{} {en} : {quoi} {vu:.2} < {seuil}", p.nom);
                    }
                }
            }
        }
    }

    #[test]
    fn la_barre_d_etat_est_celle_du_css() {
        for p in &PALETTES {
            let jeton = if p.attribut().is_none() {
                "surface"
            } else {
                "tel-bg"
            };
            let (clair, sombre) = p.barre("");
            assert_eq!(rvb(clair), jetons(p.cle, 0)[jeton], "{}", p.nom);
            assert_eq!(rvb(sombre), jetons(p.cle, 1)[jeton], "{}", p.nom);
            assert_eq!(p.barre("dark"), (sombre, sombre));
        }
        assert_eq!(Palette::du_compte("fluo").cle, "atelier");
    }
}
