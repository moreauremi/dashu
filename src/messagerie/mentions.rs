//! Les mentions « @ » d'un message (SPEC, « Messagerie »).
//!
//! Le message reste du texte : `@` suivi du nom affiché d'un membre actif
//! (sans son « @ » de tête), ou `@tous` dans un groupe. Le serveur compare le
//! texte aux noms des membres au moment de notifier ; l'écran fait la même
//! comparaison (`frontend/js/mentions.js`). La table de cas `tests/mentions.json`
//! sert aux deux.
//!
//! Règles : le nom le plus long d'abord ; casse exacte ; ni lettre ni chiffre
//! collé avant le « @ » (« a@Karim » est une adresse), ni après le nom
//! (« @Karimo » n'est pas « @Karim »). Deux homonymes : les deux.

/// Ce qu'un texte mentionne.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Mentions {
    /// Les rangs, dans la liste de noms reçue, des membres nommés (sans doublon, croissants).
    pub(super) membres: Vec<usize>,
    /// `@tous` (dans un groupe).
    pub(super) tous: bool,
}

fn colle(c: Option<char>) -> bool {
    c.is_some_and(char::is_alphanumeric)
}

/// `noms` : le nom affiché de chaque membre actif, sans « @ » de tête. `groupe` : `@tous` n'existe qu'en groupe.
pub(super) fn reconnaitre(texte: &str, noms: &[String], groupe: bool) -> Mentions {
    let mut ordre: Vec<usize> = (0..noms.len()).filter(|&i| !noms[i].is_empty()).collect();
    ordre.sort_by_key(|&i| std::cmp::Reverse(noms[i].chars().count()));
    let mut trouve = Mentions::default();
    // La lecture reprend après le nom trouvé : un « @ » dans un nom n'en ouvre pas un autre.
    let mut depuis = 0;
    while let Some(trou) = texte[depuis..].find('@') {
        let i = depuis + trou;
        depuis = i + 1;
        if colle(texte[..i].chars().next_back()) {
            continue;
        }
        let reste = &texte[i + 1..];
        let fin_ok = |nom: &str| !colle(reste[nom.len()..].chars().next());
        if let Some(&k) = ordre
            .iter()
            .find(|&&k| reste.starts_with(&noms[k]) && fin_ok(&noms[k]))
        {
            trouve
                .membres
                .extend((0..noms.len()).filter(|&j| noms[j] == noms[k]));
            depuis += noms[k].len();
        } else if groupe && reste.starts_with("tous") && fin_ok("tous") {
            trouve.tous = true;
            depuis += 4;
        }
    }
    trouve.membres.sort_unstable();
    trouve.membres.dedup();
    trouve
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Cas {
        nom: String,
        membres: Vec<String>,
        groupe: bool,
        texte: String,
        mentionnes: Vec<usize>,
        tous: bool,
    }

    /// La table commune à l'écran (`tests/js/messages-ecran.mjs`) et au serveur.
    #[test]
    fn la_table_de_cas_commune() {
        let table: Vec<Cas> =
            serde_json::from_str(include_str!("../../tests/mentions.json")).unwrap();
        assert!(table.len() >= 15);
        for cas in table {
            let vu = reconnaitre(&cas.texte, &cas.membres, cas.groupe);
            assert_eq!(vu.membres, cas.mentionnes, "{}", cas.nom);
            assert_eq!(vu.tous, cas.tous, "{}", cas.nom);
        }
    }
}
