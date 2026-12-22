//! Import et export des fiches au format `question;réponse`.
//!
//! Le projet n'a pas de bibliothèque CSV : c'est un petit analyseur, un
//! sous-ensemble de la RFC 4180 (une fiche par ligne ; champ entre guillemets
//! s'il contient le séparateur ou un saut de ligne, guillemet doublé `""`).
//! Le séparateur est `;` ou la tabulation (un copier-coller depuis Excel donne
//! des tabulations). Fonctions pures, testées sans base.
//!
//! L'export neutralise `=`, `+`, `-`, `@` en tête de champ par une apostrophe
//! (`export::csv_field`, contre l'injection de formule dans un tableur) ;
//! l'import la retire, pour que l'export se réimporte à l'identique.
//! raccourci : un texte qui commence vraiment par `'=` (apostrophe puis signe)
//! perd son apostrophe à l'aller-retour ; à corriger si un étudiant le demande.

use super::{Carte, QUESTION_MAX, REPONSE_MAX, champ};
use crate::export::csv_field;
use crate::web::AppError;

/// Lignes (fiches) au plus par envoi.
pub const LIGNES_MAX: usize = 500;
/// Caractères au plus par envoi.
pub const CARACTERES_MAX: usize = 200_000;
/// Lignes refusées nommées dans le message ; les autres sont comptées.
const REFUS_NOMMES: usize = 10;

struct Enregistrement {
    /// Numéro de la première ligne de l'enregistrement (1 pour la première).
    ligne: usize,
    champs: Vec<String>,
}

/// Coupe le texte en enregistrements, sans rien valider d'autre que les
/// guillemets. Les lignes vides sont ignorées.
fn decouper(texte: &str) -> Result<Vec<Enregistrement>, String> {
    let mut sortie = Vec::new();
    let mut champs: Vec<String> = Vec::new();
    let mut champ = String::new();
    let mut entre_guillemets = false;
    let mut ferme = false; // juste après un guillemet fermant
    let mut ligne = 1;
    let mut debut = 1;

    let mut fin = |champs: &mut Vec<String>, champ: &mut String, debut: usize| {
        champs.push(std::mem::take(champ));
        let enregistrement = std::mem::take(champs);
        let vide = enregistrement.len() == 1 && enregistrement[0].trim().is_empty();
        if !vide {
            sortie.push(Enregistrement {
                ligne: debut,
                champs: enregistrement,
            });
        }
    };

    let mut chars = texte.chars().peekable();
    while let Some(c) = chars.next() {
        if entre_guillemets {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    champ.push('"');
                }
                '"' => {
                    entre_guillemets = false;
                    ferme = true;
                }
                '\r' if chars.peek() == Some(&'\n') => {}
                '\n' => {
                    ligne += 1;
                    champ.push('\n');
                }
                c => champ.push(c),
            }
            continue;
        }
        match c {
            '"' if champ.is_empty() && !ferme => entre_guillemets = true,
            ';' | '\t' => {
                champs.push(std::mem::take(&mut champ));
                ferme = false;
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' => {
                fin(&mut champs, &mut champ, debut);
                ferme = false;
                ligne += 1;
                debut = ligne;
            }
            _ if ferme => {
                return Err(format!(
                    "Ligne {debut} : du texte suit un guillemet fermant (sépare les champs par « ; »)."
                ));
            }
            c => champ.push(c),
        }
    }
    if entre_guillemets {
        return Err(format!(
            "Ligne {debut} : un guillemet n'est jamais refermé."
        ));
    }
    if !champs.is_empty() || !champ.is_empty() || ferme {
        fin(&mut champs, &mut champ, debut);
    }
    Ok(sortie)
}

/// « Question », « Réponse », sans casse ni accent.
fn entete(champs: &[String]) -> bool {
    let sans_accent = |s: &str| s.trim().to_lowercase().replace(['é', 'è', 'ê'], "e");
    champs.len() == 2
        && sans_accent(&champs[0]) == "question"
        && sans_accent(&champs[1]) == "reponse"
}

/// L'apostrophe que l'export met devant `=`, `+`, `-`, `@`.
fn sans_apostrophe(champ: &str) -> &str {
    let mut chars = champ.chars();
    match (chars.next(), chars.next()) {
        (Some('\''), Some('=' | '+' | '-' | '@')) => &champ[1..],
        _ => champ,
    }
}

/// Analyse un texte collé : les fiches (question, réponse), ou le message qui
/// nomme les lignes refusées. Tout ou rien : une seule ligne refusée refuse
/// l'envoi entier.
pub fn analyser(texte: &str) -> Result<Vec<(String, String)>, String> {
    let texte = texte.strip_prefix('\u{feff}').unwrap_or(texte);
    if texte.chars().count() > CARACTERES_MAX {
        return Err("200 000 caractères au plus par envoi.".into());
    }
    let mut enregistrements = decouper(texte)?;
    if enregistrements.first().is_some_and(|e| entete(&e.champs)) {
        enregistrements.remove(0);
    }
    if enregistrements.is_empty() {
        return Err("Rien à importer : colle des lignes « question;réponse ».".into());
    }
    if enregistrements.len() > LIGNES_MAX {
        return Err(format!(
            "500 lignes au plus par envoi ({} reçues).",
            enregistrements.len()
        ));
    }

    let mut fiches = Vec::new();
    let mut refus = Vec::new();
    for e in &enregistrements {
        if e.champs.len() != 2 {
            refus.push(format!(
                "Ligne {} : {} champ{}, il en faut deux (question et réponse, séparées par « ; » ou une tabulation).",
                e.ligne,
                e.champs.len(),
                if e.champs.len() > 1 { "s" } else { "" }
            ));
            continue;
        }
        let q = champ(
            "Question",
            sans_apostrophe(e.champs[0].trim()),
            QUESTION_MAX,
            true,
        );
        let r = champ(
            "Réponse",
            sans_apostrophe(e.champs[1].trim()),
            REPONSE_MAX,
            true,
        );
        match (q, r) {
            (Ok(q), Ok(r)) => fiches.push((q, r)),
            (q, r) => {
                for erreur in [q.err(), r.err()].into_iter().flatten() {
                    if let AppError::BadRequest(message) = erreur {
                        refus.push(format!("Ligne {} : {message}", e.ligne));
                    }
                }
            }
        }
    }
    if refus.is_empty() {
        return Ok(fiches);
    }
    let autres = refus.len().saturating_sub(REFUS_NOMMES);
    refus.truncate(REFUS_NOMMES);
    let suite = if autres == 0 {
        String::new()
    } else {
        let s = if autres > 1 { "s" } else { "" };
        format!(" Et {autres} autre{s} ligne{s} refusée{s}.")
    };
    Err(format!(
        "Import refusé, rien n'est enregistré. {}{suite}",
        refus.join(" ")
    ))
}

/// Un champ pour l'export : `csv_field`, et entre guillemets s'il contient
/// une tabulation (le séparateur de l'import).
fn champ_csv(valeur: &str) -> String {
    let f = csv_field(valeur);
    if f.contains('\t') && !f.starts_with('"') {
        format!("\"{f}\"")
    } else {
        f
    }
}

/// Le paquet en CSV : BOM (Excel), en-tête, une fiche par ligne, `\r\n`.
pub fn ecrire(cartes: &[Carte]) -> String {
    let mut sortie = String::from("\u{feff}question;réponse\r\n");
    for c in cartes {
        sortie.push_str(&champ_csv(&c.question));
        sortie.push(';');
        sortie.push_str(&champ_csv(&c.reponse));
        sortie.push_str("\r\n");
    }
    sortie
}

#[cfg(test)]
mod tests {
    use super::*;

    fn carte(q: &str, r: &str) -> Carte {
        Carte {
            id: 0,
            paquet_id: 0,
            space_id: 0,
            question: q.into(),
            reponse: r.into(),
            etape: None,
            echeance: None,
        }
    }

    fn paire(q: &str, r: &str) -> (String, String) {
        (q.to_string(), r.to_string())
    }

    #[test]
    fn point_virgule_tabulation_en_tete_et_fins_de_ligne() {
        let texte = "\u{feff}Question;Réponse\r\nQu'est-ce qu'un VLAN ?;Un réseau isolé\r\nDNS\tNoms en adresses\r\n\r\n";
        assert_eq!(
            analyser(texte).unwrap(),
            [
                paire("Qu'est-ce qu'un VLAN ?", "Un réseau isolé"),
                paire("DNS", "Noms en adresses")
            ]
        );
        // L'en-tête se reconnaît sans accent ni casse ; sans lui, rien n'est perdu.
        assert_eq!(
            analyser("question;reponse\na;b").unwrap(),
            [paire("a", "b")]
        );
        assert_eq!(analyser("question;autre\na;b").unwrap().len(), 2);
    }

    #[test]
    fn guillemets_separateur_et_saut_de_ligne_dans_un_champ() {
        let texte = "\"Cours 1 ; 2\";\"ligne un\nligne deux\"\n\"Il a dit \"\"oui\"\"\";ok\r\n";
        assert_eq!(
            analyser(texte).unwrap(),
            [
                paire("Cours 1 ; 2", "ligne un\nligne deux"),
                paire("Il a dit \"oui\"", "ok")
            ]
        );
        // Un champ entre guillemets vide est refusé comme un champ vide.
        assert!(analyser("\"\";b").unwrap_err().contains("Ligne 1"));
    }

    #[test]
    fn une_ligne_a_un_ou_trois_champs_refuse_tout_et_la_nomme() {
        let e = analyser("a;b\nseul\nc;d\nx;y;z\n").unwrap_err();
        assert!(e.contains("Ligne 2 : 1 champ,"), "{e}");
        assert!(e.contains("Ligne 4 : 3 champs,"), "{e}");
        assert!(e.contains("rien n'est enregistré"));
        assert!(analyser("a;\n").unwrap_err().contains("Ligne 1"));
        assert!(analyser("a;b\u{0007}\n").unwrap_err().contains("contrôle"));
        assert!(analyser("\"a;b\n").unwrap_err().contains("jamais refermé"));
        assert!(
            analyser("\"a\"x;b\n")
                .unwrap_err()
                .contains("guillemet fermant")
        );
        assert!(analyser("   \n\n").unwrap_err().contains("Rien à importer"));
    }

    #[test]
    fn les_limites_de_taille() {
        let ok = "q;r\n".repeat(LIGNES_MAX);
        assert_eq!(analyser(&ok).unwrap().len(), LIGNES_MAX);
        let trop = "q;r\n".repeat(LIGNES_MAX + 1);
        assert!(analyser(&trop).unwrap_err().contains("500 lignes au plus"));
        let long = format!("{};r", "x".repeat(QUESTION_MAX + 1));
        assert!(analyser(&long).unwrap_err().contains("500 caractères"));
        let gros = "x".repeat(CARACTERES_MAX + 1);
        assert!(analyser(&gros).unwrap_err().contains("200 000"));
    }

    #[test]
    fn les_lignes_refusees_sont_comptees_au_dela_de_dix() {
        let texte = "seul\n".repeat(13);
        let e = analyser(&texte).unwrap_err();
        assert!(e.contains("Ligne 10 :") && !e.contains("Ligne 11 :"), "{e}");
        assert!(e.contains("Et 3 autres lignes refusées."), "{e}");
    }

    #[test]
    fn l_export_se_reimporte_a_l_identique() {
        let cartes = [
            carte("=SOMME(A1)", "+33 6 12"),
            carte("-1 vaut quoi ?", "@mention"),
            carte("a;b \"c\"", "ligne un\nligne deux"),
            carte("avec\ttabulation", "simple"),
            carte("Qu'est-ce que le DNS ?", "Il traduit les noms en adresses."),
        ];
        let csv = ecrire(&cartes);
        assert!(csv.starts_with("\u{feff}question;réponse\r\n"));
        // Neutralisé pour le tableur.
        assert!(csv.contains("'=SOMME(A1)"));
        let relues = analyser(&csv).unwrap();
        let attendues: Vec<_> = cartes
            .iter()
            .map(|c| paire(&c.question, &c.reponse))
            .collect();
        assert_eq!(relues, attendues);
    }
}
