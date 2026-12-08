//! Les `[[liens]]` entre notes, le titre et les sections d'un corps Markdown.
//!
//! Tout passe par pulldown-cmark (option `ENABLE_WIKILINKS`) : un lien écrit
//! dans un bloc de code ou du code en ligne n'est pas un lien, un `#` dans un
//! bloc de code n'est pas un titre. Les liens s'écrivent comme dans
//! Obsidian : `[[slug]]`, `[[slug|libellé]]`, `[[slug#titre]]`. La cible est
//! passée par `slugify` : `[[Profil Rémi]]` pointe vers `profil-remi`. Un lien
//! vers une note absente est gardé (il est « manquant »).
//!
//! Fonctions pures, sans disque ni base.

use std::ops::Range;

use pulldown_cmark::{Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};

use super::modele::slugify;

fn options() -> Options {
    Options::ENABLE_WIKILINKS | Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH
}

/// Le slug visé par la destination d'un lien wiki (`x`, `x#titre`), `None`
/// pour un lien vers un titre de la note même (`[[#titre]]`) ou une cible
/// sans lettre ni chiffre.
fn cible(dest: &str) -> Option<String> {
    let nom = dest.split('#').next().unwrap_or("");
    let slug = slugify(nom);
    (!slug.is_empty()).then_some(slug)
}

/// Les liens wiki du corps, avec leur position dans le texte source.
fn liens_places(body: &str) -> Vec<(String, Range<usize>)> {
    let mut out = Vec::new();
    for (event, range) in Parser::new_ext(body, options()).into_offset_iter() {
        if let Event::Start(Tag::Link {
            link_type: LinkType::WikiLink { .. },
            dest_url,
            ..
        }) = event
            && let Some(slug) = cible(&dest_url)
        {
            out.push((slug, range));
        }
    }
    out
}

/// Les slugs visés par les `[[liens]]` du corps, sans doublon, dans l'ordre
/// d'apparition.
pub fn extraire(body: &str) -> Vec<String> {
    let mut slugs: Vec<String> = Vec::new();
    for (slug, _) in liens_places(body) {
        if !slugs.contains(&slug) {
            slugs.push(slug);
        }
    }
    slugs
}

/// Réécrit `[[ancien]]` en `[[nouveau]]` (libellé et `#titre` gardés), hors
/// des blocs de code. Rend le nouveau corps et le nombre de liens réécrits.
pub fn reecrire(body: &str, ancien: &str, nouveau: &str) -> (String, usize) {
    let mut out = body.to_string();
    let mut count = 0;
    // De la fin vers le début : les positions restent justes.
    for (slug, range) in liens_places(body).into_iter().rev() {
        if slug != ancien {
            continue;
        }
        let source = &body[range.clone()];
        let Some(inner) = source.strip_prefix("[[") else {
            continue;
        };
        // La cible va jusqu'au premier `|`, `#` ou `]`.
        let fin = inner.find(['|', '#', ']']).unwrap_or(inner.len());
        let debut = range.start + 2;
        out.replace_range(debut..debut + fin, nouveau);
        count += 1;
    }
    (out, count)
}

/// Un titre du corps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Titre {
    pub niveau: usize,
    pub texte: String,
    /// Début de la ligne du titre.
    pub debut: usize,
    /// Début du contenu sous le titre (après sa ligne).
    pub contenu: usize,
}

fn niveau(level: HeadingLevel) -> usize {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// Les titres du corps, dans l'ordre (ceux d'un bloc de code n'en sont pas).
pub fn titres(body: &str) -> Vec<Titre> {
    let mut out = Vec::new();
    let mut courant: Option<Titre> = None;
    for (event, range) in Parser::new_ext(body, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let fin = range.end.min(body.len());
                let contenu = if body[..fin].ends_with('\n') {
                    fin
                } else {
                    body[fin..].find('\n').map_or(body.len(), |i| fin + i + 1)
                };
                courant = Some(Titre {
                    niveau: niveau(level),
                    texte: String::new(),
                    debut: range.start,
                    contenu,
                });
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some(titre) = courant.as_mut() {
                    titre.texte.push_str(&text);
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(mut titre) = courant.take() {
                    titre.texte = titre.texte.trim().to_string();
                    out.push(titre);
                }
            }
            _ => {}
        }
    }
    out
}

/// Le titre d'une note : son premier titre de niveau 1, sinon le slug.
pub fn titre(body: &str, slug: &str) -> String {
    titres(body)
        .into_iter()
        .find(|t| t.niveau == 1 && !t.texte.is_empty())
        .map_or_else(|| slug.to_string(), |t| t.texte)
}

/// La section qui porte ce titre : du début de la ligne du titre jusqu'au
/// titre suivant de même niveau ou plus haut. Rend `(section entière,
/// contenu sous le titre)`. Le titre demandé est comparé sans casse ni
/// accent, `#` du début ignorés.
pub fn section(body: &str, demande: &str) -> Option<(Range<usize>, Range<usize>)> {
    let voulu = slugify(demande.trim_start_matches('#'));
    if voulu.is_empty() {
        return None;
    }
    let titres = titres(body);
    let (i, titre) = titres
        .iter()
        .enumerate()
        .find(|(_, t)| slugify(&t.texte) == voulu)?;
    let fin = titres[i + 1..]
        .iter()
        .find(|t| t.niveau <= titre.niveau)
        .map_or(body.len(), |t| t.debut);
    let contenu = titre.contenu.min(fin);
    Some((titre.debut..fin, contenu..fin))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trois_formes_de_liens() {
        let body = "Voir [[a]], [[Profil Rémi|Rémi]] et [[c#Un titre]].\n";
        assert_eq!(extraire(body), vec!["a", "profil-remi", "c"]);
    }

    #[test]
    fn code_ignore_et_doublons() {
        let body = "[[a]] [[a]]\n\n```\n[[b]]\n```\n\n`[[c]]` [[#local]]\n";
        assert_eq!(extraire(body), vec!["a"]);
    }

    #[test]
    fn reecriture_garde_libelle_et_titre() {
        let body = "[[old]] [[old|L]] [[old#T]] [[other]]\n```\n[[old]]\n```\n";
        let (out, n) = reecrire(body, "old", "neuf");
        assert_eq!(n, 3);
        assert_eq!(
            out,
            "[[neuf]] [[neuf|L]] [[neuf#T]] [[other]]\n```\n[[old]]\n```\n"
        );
    }

    #[test]
    fn titre_et_sections() {
        let body = "# Grand titre\n\nIntro\n\n## Un\n\nA\n\n```\n# pas un titre\n```\n\n### Sous\n\nB\n\n## Deux\n\nC\n";
        assert_eq!(titre(body, "x"), "Grand titre");
        assert_eq!(titre("sans titre\n", "x"), "x");
        let (tout, contenu) = section(body, "un").unwrap();
        assert!(body[tout.clone()].starts_with("## Un\n"));
        assert!(body[tout].contains("### Sous"));
        assert!(body[contenu.clone()].starts_with("\nA"));
        assert!(!body[contenu].contains("Deux"));
        assert!(section(body, "## Deux").is_some());
        assert!(section(body, "pas un titre").is_none());
    }
}
