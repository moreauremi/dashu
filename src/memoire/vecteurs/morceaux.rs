//! Découpage d'un texte Markdown en morceaux pour l'encodeur.
//!
//! Le modèle tronque à 512 jetons : un morceau fait 300 mots au plus
//! (environ 450 jetons en français). On coupe sur les titres et les
//! paragraphes ; 40 mots du morceau précédent ouvrent le suivant ; le titre
//! de la note est répété en tête de chaque morceau.

/// Mots par morceau, au plus (chevauchement compris).
pub const MOTS_MAX: usize = 300;
/// Un titre ouvre un nouveau morceau quand le courant a déjà ce nombre de mots.
pub const MOTS_MIN: usize = 200;
/// Mots repris du morceau précédent.
pub const CHEVAUCHEMENT: usize = 40;

/// Un bloc : un titre, ou un paragraphe (ou un bout de paragraphe trop long).
struct Bloc {
    texte: String,
    mots: usize,
    titre: bool,
}

fn blocs(corps: &str) -> Vec<Bloc> {
    let mut sortie = Vec::new();
    let mut courant: Vec<&str> = Vec::new();
    let mut vider = |courant: &mut Vec<&str>, titre: bool| {
        if courant.is_empty() {
            return;
        }
        let texte = courant.join("\n");
        courant.clear();
        let mots: Vec<&str> = texte.split_whitespace().collect();
        if mots.len() <= MOTS_MAX - CHEVAUCHEMENT {
            sortie.push(Bloc {
                mots: mots.len(),
                texte,
                titre,
            });
        } else {
            // Un paragraphe trop long (sans saut de ligne) est coupé par mots.
            for bout in mots.chunks(MOTS_MAX - CHEVAUCHEMENT) {
                sortie.push(Bloc {
                    mots: bout.len(),
                    texte: bout.join(" "),
                    titre: false,
                });
            }
        }
    };
    for ligne in corps.lines() {
        if ligne.trim().is_empty() {
            vider(&mut courant, false);
        } else if ligne.trim_start().starts_with('#') {
            vider(&mut courant, false);
            courant.push(ligne);
            vider(&mut courant, true);
        } else {
            courant.push(ligne);
        }
    }
    vider(&mut courant, false);
    sortie
}

/// Les morceaux de `corps`, chacun précédé de `titre`. Vide si le corps l'est.
pub fn decouper(titre: &str, corps: &str) -> Vec<String> {
    let mut morceaux = Vec::new();
    // Ce qui s'accumule : le chevauchement, puis les blocs neufs.
    let mut parties: Vec<String> = Vec::new();
    let mut total = 0;
    let mut neufs = 0;
    let mut emettre = |parties: &mut Vec<String>, total: &mut usize, neufs: &mut usize| {
        let texte = parties.join("\n\n");
        morceaux.push(format!("{titre}\n\n{texte}"));
        let mots: Vec<&str> = texte.split_whitespace().collect();
        let queue = mots[mots.len().saturating_sub(CHEVAUCHEMENT)..].join(" ");
        *total = mots.len().min(CHEVAUCHEMENT);
        *neufs = 0;
        *parties = vec![queue];
    };
    for bloc in blocs(corps) {
        if neufs > 0 && (total + bloc.mots > MOTS_MAX || (bloc.titre && neufs >= MOTS_MIN)) {
            emettre(&mut parties, &mut total, &mut neufs);
        }
        parties.push(bloc.texte);
        total += bloc.mots;
        neufs += bloc.mots;
    }
    if neufs > 0 {
        emettre(&mut parties, &mut total, &mut neufs);
    }
    morceaux
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mots(n: usize, mot: &str) -> String {
        vec![mot; n].join(" ")
    }

    fn nb_mots(m: &str) -> usize {
        m.split_whitespace().count()
    }

    #[test]
    fn vide() {
        assert!(decouper("Titre", "").is_empty());
        assert!(decouper("Titre", "  \n\n \n").is_empty());
    }

    #[test]
    fn court_un_seul_morceau_avec_titre() {
        let m = decouper("Ma note", "# Intro\n\nBonjour le monde.");
        assert_eq!(m, vec!["Ma note\n\n# Intro\n\nBonjour le monde."]);
    }

    #[test]
    fn long_paragraphe_sans_saut_de_ligne() {
        let m = decouper("T", &mots(1000, "mot"));
        assert!(m.len() >= 4, "{}", m.len());
        for x in &m {
            assert!(nb_mots(x) <= MOTS_MAX + 1, "{}", nb_mots(x));
            assert!(x.starts_with("T\n\n"));
        }
        // Les 1000 mots sont tous couverts (le chevauchement en répète).
        let neufs: usize = m.iter().map(|x| nb_mots(x) - 1).sum();
        assert!(neufs >= 1000);
    }

    #[test]
    fn paragraphes_coupes_aux_frontieres_avec_chevauchement() {
        let corps = (0..6)
            .map(|i| mots(100, &format!("p{i}")))
            .collect::<Vec<_>>()
            .join("\n\n");
        let m = decouper("T", &corps);
        assert!(m.len() >= 2);
        for x in &m {
            assert!(nb_mots(x) <= MOTS_MAX + 1);
        }
        // Le deuxième morceau reprend la fin du premier.
        assert!(m[1].starts_with("T\n\np2 p2"), "{}", &m[1][..30]);
        assert!(m[1].contains("p3"));
    }

    #[test]
    fn un_titre_ouvre_un_morceau_quand_le_courant_est_assez_long() {
        let corps = format!(
            "# A\n\n{}\n\n# B\n\ncourte suite\n\n# C\n\nfin",
            mots(210, "alpha")
        );
        let m = decouper("T", &corps);
        assert_eq!(m.len(), 2);
        assert!(m[1].contains("# B"));
        // Le titre court qui suit ne coupe pas : B et C vont ensemble.
        assert!(m[1].contains("# C"));
    }

    #[test]
    fn unicode_et_ponctuation() {
        let m = decouper(
            "Café ☕",
            "# Été\n\nL'été à Noël : ça marche ! 日本語 テキスト",
        );
        assert_eq!(m.len(), 1);
        assert!(m[0].starts_with("Café ☕\n\n"));
        assert!(m[0].contains("日本語"));
    }
}
