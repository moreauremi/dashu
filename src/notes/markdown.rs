//! Markdown -> HTML sûr.
//!
//! Trois étapes :
//!   1. pulldown-cmark transforme le Markdown en HTML (tableaux, cases à
//!      cocher, texte barré) ;
//!   2. au passage, syntect colore les blocs de code, sous forme de
//!      `<span class="hl-…">` (des classes, pas de styles en ligne) ;
//!   3. ammonia nettoie le résultat : il ne garde qu'une liste blanche de
//!      balises et d'attributs. Scripts, gestionnaires `onclick`, liens
//!      `javascript:`, iframes… tout le reste disparaît.
//!
//! L'étape 3 passe sur *tout* le HTML, y compris celui produit par la
//! coloration : rien n'arrive au navigateur sans avoir été nettoyé.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::LazyLock;

use ammonia::Builder;
use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd, html};
use syntect::html::{ClassStyle, ClassedHTMLGenerator};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

use crate::web::escape;

/// Préfixe des classes de coloration. C'est le seul motif de classe
/// qu'ammonia laisse passer : une note ne peut pas emprunter les classes de
/// l'interface pour se déguiser en bouton ou en bandeau.
const HL_PREFIX: &str = "hl-";

/// Grammaires de coloration, chargées à la première note contenant du code.
static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);

static SANITIZER: LazyLock<Builder<'static>> = LazyLock::new(|| sanitizer(&[], Images::Toutes));

/// Le nettoyage des notes de la mémoire : le même, plus les deux classes des
/// liens wiki (sur `<a>` et `<span>`, et nulle part ailleurs).
static WIKI_SANITIZER: LazyLock<Builder<'static>> =
    LazyLock::new(|| sanitizer(&["wiki-lien", "wiki-manquant"], Images::Locales));

/// Le nettoyage des rapports de run : celui des notes, sans classe de lien
/// wiki, mais comme la mémoire sans image distante.
static RUN_SANITIZER: LazyLock<Builder<'static>> =
    LazyLock::new(|| sanitizer(&[], Images::Locales));

/// Le nettoyage d'une note donnée dans Messages : aucune image.
static DONNEE_SANITIZER: LazyLock<Builder<'static>> =
    LazyLock::new(|| sanitizer(&[], Images::Aucune));

/// Les images qu'un rendu garde.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Images {
    Toutes,
    /// Celles de dashu seulement.
    Locales,
    /// Aucune : un `<img>` reste, sans un seul attribut.
    Aucune,
}

/// Une adresse d'image qui sort de dashu : avec un schéma (`http:`,
/// `https:`, `data:`…) ou protocole relatif (`//hôte/…`). Seule une adresse
/// relative est « locale ».
fn est_distante(src: &str) -> bool {
    let src = src.trim_start_matches(|c: char| c.is_whitespace() || c.is_control());
    if src.starts_with("//") || src.starts_with('\\') || src.starts_with("/\\") {
        return true;
    }
    let schema = src.split(['/', '?', '#']).next().unwrap_or("");
    schema.contains(':')
}

/// Le nettoyeur ammonia. `classes` : les seules classes, hors coloration du
/// code, qu'une note peut garder (des noms exacts, pas un motif).
/// `Images::Locales` : l'`src` d'un `<img>` qui sort de dashu est
/// retiré. Une image distante se chargerait toute seule à l'ouverture de la
/// page : elle révélerait l'adresse de Rémi et le moment de sa lecture à
/// celui qui a écrit la note (ou le rapport), et pourrait porter des données
/// dans l'adresse.
fn sanitizer(classes: &'static [&'static str], images: Images) -> Builder<'static> {
    let mut builder = Builder::default();
    builder
        // Cases à cocher des listes de tâches : `- [ ] à faire`. Le type et
        // l'état désactivé sont imposés : quoi qu'écrive la note, un <input>
        // ne peut être qu'une case à cocher inerte, jamais un champ de saisie.
        .add_tags(["input"])
        .add_tag_attributes("input", ["checked"])
        .set_tag_attribute_value("input", "type", "checkbox")
        .set_tag_attribute_value("input", "disabled", "")
        // Classes de coloration sur les blocs de code.
        .add_tag_attributes("span", ["class"])
        .add_tag_attributes("code", ["class"])
        .add_tag_attributes("pre", ["class"])
        .attribute_filter(move |element, attribute, value| match attribute {
            _ if images == Images::Aucune && element == "img" => None,
            "src" if images == Images::Locales && element == "img" && est_distante(value) => None,
            "class" => {
                let kept: Vec<&str> = value
                    .split_whitespace()
                    .filter(|c| c.starts_with(HL_PREFIX) || classes.contains(c))
                    .collect();
                if kept.is_empty() {
                    None
                } else {
                    Some(Cow::Owned(kept.join(" ")))
                }
            }
            _ => Some(Cow::Borrowed(value)),
        })
        // Les liens sortants ne transmettent ni l'adresse de la note ni
        // l'accès à la fenêtre d'origine.
        .link_rel(Some("noopener noreferrer nofollow"));
    if !classes.is_empty() {
        builder.add_tag_attributes("a", ["class"]);
    }
    builder
}

/// Extensions Markdown reconnues, au rendu comme dans les extraits.
fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH
}

/// Rend une note en HTML prêt à être inséré dans la page.
pub fn render(markdown: &str) -> String {
    SANITIZER
        .clean(&unsafe_html(markdown, options(), None, false))
        .to_string()
}

/// Rend le rapport d'un run de la mémoire de Claude : comme [`render`], mais
/// une image distante (`http:`, `https:`, `//`, `data:`) devient un simple
/// lien, ou disparaît si elle est écrite en HTML. Un agent peut y avoir
/// recopié du texte venu du web.
pub fn render_run(markdown: &str) -> String {
    RUN_SANITIZER
        .clean(&unsafe_html(markdown, options(), None, true))
        .to_string()
}

/// Rend une note donnée dans Messages : comme [`render_run`], et aucune image de
/// Survol non plus, en Markdown ou en HTML. L'accès porte sur la note, pas sur
/// ce qu'elle montre. Un lien garde son texte et son adresse ordinaire.
pub fn render_donnee(markdown: &str) -> String {
    DONNEE_SANITIZER
        .clean(&unsafe_html(markdown, options(), None, true))
        .to_string()
        // Sans attribut, toute image restante s'écrit exactement ainsi.
        .replace("<img>", "[Image non partagée]")
}

/// Rend une note de la mémoire de Claude (`src/memoire`) : comme [`render`],
/// avec les liens wiki d'Obsidian. `[[slug]]`, `[[slug|libellé]]` et
/// `[[slug#titre]]` deviennent des liens vers `<base>/<slug>` ; ceux d'un bloc
/// de code restent du texte. Tous les liens sont supposés vers une note qui
/// existe ; voir [`render_wiki_with`] pour marquer les manquants. Comme pour
/// [`render_run`], une image distante n'est jamais chargée : elle devient un
/// lien (Markdown) ou perd son adresse (HTML).
pub fn render_wiki(markdown: &str, base: &str) -> String {
    render_wiki_with(markdown, base, |_| true)
}

/// Comme [`render_wiki`], où `exists(slug)` dit si la note visée existe. Un
/// lien vers une note absente n'est pas cliquable : un `<span
/// class="wiki-manquant">`, que la feuille de style marque. Un lien dont le
/// slug est invalide reste du texte.
pub fn render_wiki_with(markdown: &str, base: &str, exists: impl Fn(&str) -> bool) -> String {
    let wiki = Wiki {
        base: base.trim_end_matches('/'),
        exists: &exists,
    };
    WIKI_SANITIZER
        .clean(&unsafe_html(
            markdown,
            options() | Options::ENABLE_WIKILINKS,
            Some(&wiki),
            true,
        ))
        .to_string()
}

/// Où mènent les liens wiki, et quelles notes existent.
struct Wiki<'a> {
    base: &'a str,
    exists: &'a dyn Fn(&str) -> bool,
}

impl Wiki<'_> {
    /// La balise ouvrante d'un lien wiki (`dest` : `slug` ou `slug#titre`) et
    /// la balise fermante qui va avec, ou `None` si le slug n'est pas valable.
    fn open(&self, dest: &str) -> Option<(String, &'static str)> {
        let slug = dest.split('#').next().unwrap_or("").trim();
        // Un slug valable ne contient ni guillemet ni chevron : rien à échapper.
        if !crate::memoire::modele::valid_slug(slug) {
            return None;
        }
        Some(if (self.exists)(slug) {
            (
                format!(r#"<a class="wiki-lien" href="{}/{slug}">"#, self.base),
                "</a>",
            )
        } else {
            (
                r#"<span class="wiki-manquant" title="Note manquante">"#.to_string(),
                "</span>",
            )
        })
    }
}

/// Le HTML brut de la note, avant le nettoyage : tout ce qu'il contient est
/// encore à ne pas croire.
fn unsafe_html(
    markdown: &str,
    options: Options,
    wiki: Option<&Wiki>,
    sans_images_distantes: bool,
) -> String {
    let mut events = Vec::new();
    // Bloc de code en cours : (langage, contenu accumulé).
    let mut code: Option<(String, String)> = None;
    // Pour chaque lien ouvert, la balise fermante à poser à sa place
    // (`Some("")` : lien wiki invalide, seul son texte reste), ou `None` pour
    // un lien ordinaire, que pulldown-cmark referme lui-même.
    let mut links: Vec<Option<&'static str>> = Vec::new();
    // Pour chaque image ouverte, vrai si elle est devenue un lien.
    let mut images: Vec<bool> = Vec::new();
    // Texte libre (ni code, ni lien, ni image) : pulldown-cmark le coupe à
    // chaque `_` ou `&`, donc au milieu d'une adresse.
    let mut texte = String::new();

    for event in Parser::new_ext(markdown, options) {
        let event = match event {
            Event::Text(t) if code.is_none() && links.is_empty() && images.is_empty() => {
                texte.push_str(&t);
                continue;
            }
            autre => autre,
        };
        avec_liens(&mut events, std::mem::take(&mut texte));
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                code = Some((lang, String::new()));
            }
            Event::Text(text) if code.is_some() => {
                if let Some((_, buffer)) = code.as_mut() {
                    buffer.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((lang, source)) = code.take() {
                    events.push(Event::Html(highlight(&lang, &source).into()));
                }
            }
            Event::Start(Tag::Link {
                link_type: LinkType::WikiLink { .. },
                dest_url,
                ..
            }) => match wiki.and_then(|w| w.open(&dest_url)) {
                Some((open, close)) => {
                    events.push(Event::Html(open.into()));
                    links.push(Some(close));
                }
                None => links.push(Some("")),
            },
            Event::Start(Tag::Image {
                dest_url,
                title,
                id,
                ..
            }) if sans_images_distantes && est_distante(&dest_url) => {
                images.push(true);
                events.push(Event::Start(Tag::Link {
                    link_type: LinkType::Inline,
                    dest_url,
                    title,
                    id,
                }));
                events.push(Event::Text("[image] ".into()));
            }
            Event::Start(start @ Tag::Image { .. }) => {
                images.push(false);
                events.push(Event::Start(start));
            }
            Event::End(TagEnd::Image) => match images.pop() {
                Some(true) => events.push(Event::End(TagEnd::Link)),
                _ => events.push(Event::End(TagEnd::Image)),
            },
            Event::Start(start @ Tag::Link { .. }) => {
                links.push(None);
                events.push(Event::Start(start));
            }
            Event::End(TagEnd::Link) => match links.pop() {
                Some(Some(close)) => events.push(Event::Html(close.into())),
                _ => events.push(Event::End(TagEnd::Link)),
            },
            other => events.push(other),
        }
    }
    avec_liens(&mut events, texte);

    let mut out = String::with_capacity(markdown.len() * 3 / 2);
    html::push_html(&mut out, events.into_iter());
    out
}

/// Ajoute un texte, ses adresses écrites telles quelles en liens.
fn avec_liens(events: &mut Vec<Event<'_>>, texte: String) {
    let mut fait = 0;
    for plage in adresses_nues(&texte) {
        let url = &texte[plage.clone()];
        let href = if url.starts_with(['w', 'W']) {
            format!("https://{url}")
        } else {
            url.to_string()
        };
        events.push(Event::Text(texte[fait..plage.start].to_string().into()));
        events.push(Event::Start(Tag::Link {
            link_type: LinkType::Autolink,
            dest_url: href.into(),
            title: "".into(),
            id: "".into(),
        }));
        events.push(Event::Text(url.to_string().into()));
        events.push(Event::End(TagEnd::Link));
        fait = plage.end;
    }
    if fait < texte.len() {
        events.push(Event::Text(texte[fait..].to_string().into()));
    }
}

/// Où sont les adresses `http://`, `https://` et `www.` d'un texte, sans la
/// ponctuation ni la parenthèse qui les suivent. Les mêmes règles que
/// `trouver` (frontend/editor/adresses.js) : cas communs dans
/// tests/js/adresses.json.
fn adresses_nues(texte: &str) -> Vec<Range<usize>> {
    let hors = |c: char| c.is_whitespace() || "<>\"«»“”\u{feff}\u{fffc}".contains(c);
    let en_trop = |url: &str, ouvrante: char, fermante: char| {
        url.matches(fermante).count() > url.matches(ouvrante).count()
    };
    let mut trouvees = Vec::new();
    let mut avant = ' ';
    let mut fin = 0;
    for (debut, c) in texte.char_indices() {
        let libre = debut >= fin && !avant.is_alphanumeric() && !"_@/.:-".contains(avant);
        avant = c;
        if !libre {
            continue;
        }
        let reste = &texte[debut..];
        let Some(prefixe) = ["https://", "http://", "www."].into_iter().find(|p| {
            reste
                .get(..p.len())
                .is_some_and(|d| d.eq_ignore_ascii_case(p))
        }) else {
            continue;
        };
        let mut url = &reste[..reste.find(hors).unwrap_or(reste.len())];
        fin = debut + url.len();
        // La boucle est quadratique : un texte piégé figerait la page.
        if url.chars().count() > 2000 {
            continue;
        }
        while let Some(derniere) = url.chars().next_back() {
            let retirer = match derniere {
                // Une parenthèse ouverte dans l'adresse en fait partie : …/Linux_(noyau).
                ')' => en_trop(url, '(', ')'),
                ']' => en_trop(url, '[', ']'),
                '}' => en_trop(url, '{', '}'),
                autre => ".,;:!?…'’*~`|".contains(autre),
            };
            if !retirer {
                break;
            }
            url = &url[..url.len() - derniere.len_utf8()];
        }
        let hote = url.get(prefixe.len()..).unwrap_or("");
        let valable = if prefixe == "www." {
            hote.split_once('.').is_some_and(|(nom, suite)| {
                !nom.is_empty()
                    && nom.chars().all(|c| c.is_alphanumeric() || c == '-')
                    && suite.starts_with(char::is_alphanumeric)
            })
        } else {
            hote.starts_with(|c: char| c.is_alphanumeric() || c == '[')
        };
        if valable {
            trouvees.push(debut..debut + url.len());
        }
    }
    trouvees
}

/// Colore un bloc de code. Langage inconnu ou absent : texte brut échappé.
fn highlight(lang: &str, source: &str) -> String {
    let syntax = if lang.is_empty() {
        None
    } else {
        SYNTAXES.find_syntax_by_token(lang)
    };
    let Some(syntax) = syntax else {
        return format!("<pre><code>{}</code></pre>", escape(source));
    };

    let mut generator = ClassedHTMLGenerator::new_with_class_style(
        syntax,
        &SYNTAXES,
        ClassStyle::SpacedPrefixed { prefix: HL_PREFIX },
    );
    for line in LinesWithEndings::from(source) {
        if generator
            .parse_html_for_line_which_includes_newline(line)
            .is_err()
        {
            return format!("<pre><code>{}</code></pre>", escape(source));
        }
    }
    format!("<pre><code>{}</code></pre>", generator.finalize())
}

/// Texte brut d'un morceau de Markdown, sur une ligne : ni `#`, ni `**`, ni
/// cases `[x]`. Sert aussi aux extraits de la recherche plein texte, qui sont
/// des morceaux du Markdown d'origine : les marqueurs de FTS5 (caractères de
/// contrôle) sont du texte pour le parseur et traversent intacts.
pub fn plain(markdown: &str) -> String {
    plain_until(markdown, usize::MAX)
}

fn plain_until(markdown: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for event in Parser::new_ext(markdown, options()) {
        let text = match event {
            Event::Text(text) | Event::Code(text) => text,
            Event::SoftBreak | Event::HardBreak | Event::End(_) => " ".into(),
            _ => continue,
        };
        out.push_str(&text);
        if out.chars().count() >= max_chars {
            break;
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// La première ligne qui a du texte, sans la syntaxe Markdown, en 60 signes au
/// plus ; vide si la note n'en a pas. Même règle que `premiereLigne`
/// (frontend/editor/format.js), qui la montre pendant la frappe.
pub fn premiere_ligne(markdown: &str) -> String {
    const SIGNES: usize = 60;
    let mut ligne = String::new();
    for event in Parser::new_ext(markdown, options()) {
        match event {
            Event::Text(text) | Event::Code(text) => ligne.push_str(&text),
            Event::SoftBreak | Event::HardBreak => ligne.push('\n'),
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::CodeBlock
                | TagEnd::Item
                | TagEnd::TableCell,
            )
            | Event::Start(Tag::List(_)) => ligne.push('\n'),
            _ => continue,
        }
        // Une ligne finie, ou bien assez de texte pour la couper.
        if ligne.trim_start().contains('\n') || ligne.len() > SIGNES * 16 {
            break;
        }
    }
    let ligne = ligne.trim_start().lines().next().unwrap_or_default();
    let ligne = ligne.split_whitespace().collect::<Vec<_>>().join(" ");
    if ligne.chars().count() <= SIGNES {
        return ligne;
    }
    let cut: String = ligne.chars().take(SIGNES).collect();
    format!("{}…", cut.trim_end())
}

/// Début du texte d'une note, sans la syntaxe Markdown, pour les listes.
pub fn excerpt(markdown: &str, max_chars: usize) -> String {
    let collapsed = plain_until(markdown, max_chars);
    if collapsed.chars().count() > max_chars {
        let cut: String = collapsed.chars().take(max_chars).collect();
        format!("{}…", cut.trim_end())
    } else {
        collapsed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_de_base() {
        let html = render("# Titre\n\nUn **gras** et un [lien](https://example.com).");
        assert!(html.contains("<h1>Titre</h1>"));
        assert!(html.contains("<strong>gras</strong>"));
        assert!(html.contains(r#"href="https://example.com""#));
        assert!(html.contains("noopener"));
    }

    #[test]
    fn premiere_ligne_d_une_note() {
        for (texte, attendu) in [
            ("", ""),
            ("\n\n---\n", ""),
            ("Lait, œufs\nPain", "Lait, œufs"),
            ("# Le **modèle** OSI\n\nSept couches", "Le modèle OSI"),
            ("- [ ] Appeler *Léa*\n- [ ] Pain", "Appeler Léa"),
            ("- a\n  - b", "a"),
            ("```\n\nlet x = 1;\nfin\n```", "let x = 1;"),
            ("| Jour | Repas |\n|---|---|\n| lundi | riz |", "Jour"),
            ("![croquis.jpg](/files/3/raw)", "croquis.jpg"),
            ("> Citation", "Citation"),
        ] {
            assert_eq!(premiere_ligne(texte), attendu, "{texte:?}");
        }
        let long = premiere_ligne(&"é".repeat(200));
        assert_eq!(long, format!("{}…", "é".repeat(60)));
    }

    #[test]
    fn tableaux_et_cases_a_cocher() {
        let html = render("| a | b |\n|---|---|\n| 1 | 2 |\n\n- [x] fait\n- [ ] à faire\n");
        assert!(html.contains("<table>"));
        assert!(html.contains("<td>1</td>"));
        assert_eq!(html.matches(r#"type="checkbox""#).count(), 2);
        assert!(html.contains("checked"));
    }

    #[test]
    fn code_colore_avec_des_classes() {
        let html = render("```rust\nfn main() { let x = 1; }\n```");
        assert!(html.contains("<pre><code>"));
        assert!(html.contains(r#"<span class="hl-"#));
        // Jamais de style en ligne : la CSP les interdit.
        assert!(!html.contains("style="));
    }

    #[test]
    fn code_sans_langage_echappe() {
        let html = render("```\n<script>alert(1)</script>\n```");
        assert!(html.contains("&lt;script&gt;"));
        assert!(!html.contains("<script>"));
    }

    // --- Critère d'acceptation : aucune injection de script via une note ---

    #[test]
    fn balise_script_supprimee() {
        let html = render("Bonjour <script>alert('xss')</script> monde");
        assert!(!html.contains("<script"));
        assert!(!html.contains("alert("));
    }

    #[test]
    fn gestionnaires_d_evenements_supprimes() {
        let html = render(r#"<img src="x" onerror="alert(1)"> <b onclick="alert(2)">gras</b>"#);
        assert!(!html.contains("onerror"));
        assert!(!html.contains("onclick"));
        assert!(html.contains("<b>gras</b>"));
    }

    #[test]
    fn adresses_nues_comme_dans_l_editeur() {
        let cas: std::collections::BTreeMap<String, Vec<String>> =
            serde_json::from_str(include_str!("../../tests/js/adresses.json")).unwrap();
        for (texte, attendu) in cas {
            let trouvees: Vec<&str> = adresses_nues(&texte)
                .into_iter()
                .map(|plage| &texte[plage])
                .collect();
            assert_eq!(trouvees, attendu, "{texte}");
        }
    }

    #[test]
    fn adresses_nues_en_liens() {
        let rel = r#"rel="noopener noreferrer nofollow""#;
        let html = render("Voir (https://exemple.fr/a_b_c?d=1&e=2), www.exemple.fr.");
        assert_eq!(
            html.trim(),
            format!(
                r#"<p>Voir (<a href="https://exemple.fr/a_b_c?d=1&amp;e=2" {rel}>https://exemple.fr/a_b_c?d=1&amp;e=2</a>), <a href="https://www.exemple.fr" {rel}>www.exemple.fr</a>.</p>"#
            )
        );
        // Ni dans du code, ni dans un lien, ni dans le texte d'une image.
        for sans in [
            "`https://a.fr`",
            "```\nhttps://a.fr\n```",
            "![https://a.fr](/x.png)",
        ] {
            assert!(!render(sans).contains("<a "), "{sans}");
        }
        for un in ["<https://a.fr>", "[https://a.fr](https://b.fr)"] {
            assert_eq!(render(un).matches("<a ").count(), 1, "{un}");
        }
        let wiki = render_wiki("[[a|https://a.fr]]", "/n");
        assert_eq!(wiki.matches("<a ").count(), 1, "{wiki}");
    }

    #[test]
    fn adresses_nues_piegees() {
        for piege in [
            "https://a.fr/\"onmouseover=\"alert(1)",
            "https://a.fr/&quot;onmouseover=&quot;alert(1)",
            "https://a.fr/'onmouseover='alert(1)",
            "https://a.fr/&lt;script&gt;alert(1)&lt;/script&gt;",
            "https://a.fr/<script>alert(1)</script>",
            "www.javascript:alert(1)",
        ] {
            let html = render(piege);
            assert!(!html.contains("<script"), "{html}");
            assert!(!html.contains(r#"href="javascript"#), "{html}");
            // Le texte peut le dire, jamais une balise.
            for balise in html.split('<').skip(1) {
                let balise = balise.split('>').next().unwrap();
                let hors_valeurs: String = balise.split('"').step_by(2).collect();
                assert!(!hors_valeurs.contains("onmouseover"), "{html}");
            }
        }
        // Un texte énorme reste du texte, sans figer le rendu.
        let long = format!("https://a.fr/{}", ")".repeat(50_000));
        assert!(!render(&long).contains("<a "));
    }

    #[test]
    fn image_avec_sa_taille() {
        let html = render("![p](/files/12/raw#1600x1200 \"Le tableau\")");
        assert!(
            html.contains(r#"src="/files/12/raw#1600x1200""#) && html.contains("Le tableau"),
            "{html}"
        );
    }

    #[test]
    fn liens_javascript_neutralises() {
        let html = render("[clic](javascript:alert(1)) <a href=\"javascript:alert(2)\">x</a>");
        assert!(!html.contains("javascript:"));
    }

    #[test]
    fn balises_dangereuses_supprimees() {
        let html = render(
            "<iframe src=\"https://evil.example\"></iframe>\
             <object data=\"x\"></object>\
             <form action=\"https://evil.example\"><input name=\"mdp\"></form>\
             <style>body{display:none}</style>\
             <svg><script>alert(1)</script></svg>\
             <math><mi xlink:href=\"javascript:alert(1)\">x</mi></math>",
        );
        for forbidden in [
            "<iframe",
            "<object",
            "<form",
            "<style",
            "<svg",
            "<script",
            "javascript:",
            "display:none",
        ] {
            assert!(
                !html.contains(forbidden),
                "{forbidden} ne devrait pas survivre : {html}"
            );
        }
    }

    #[test]
    fn styles_et_classes_de_l_interface_refuses() {
        let html = render(r#"<span class="btn hl-keyword" style="position:fixed">x</span>"#);
        assert!(!html.contains("style="));
        assert!(!html.contains("btn"));
        assert!(html.contains(r#"class="hl-keyword""#));
    }

    #[test]
    fn seules_les_cases_a_cocher_passent() {
        let html = render(r#"<input type="password" name="mdp"><input type="text">"#);
        assert!(!html.contains("password"));
        assert!(!html.contains(r#"type="text""#));
        assert!(!html.contains("name="));
        assert_eq!(html.matches(r#"type="checkbox""#).count(), 2);
        assert_eq!(html.matches("disabled").count(), 2);
    }

    #[test]
    fn extrait_sans_syntaxe() {
        assert_eq!(
            excerpt("# Titre\n\nUn **gras** et `du code`.", 100),
            "Titre Un gras et du code."
        );
        assert_eq!(excerpt("abcdefghij klm", 5), "abcde…");
        // Les cases d'une liste de tâches ne passent pas dans l'extrait.
        assert_eq!(
            excerpt("## Objectif\n\n- [x] Créer les VLAN\n- [ ] Tester", 100),
            "Objectif Créer les VLAN Tester"
        );
    }

    #[test]
    fn extrait_fts_sans_syntaxe_et_marqueurs_gardes() {
        // Morceau tel que le renvoie snippet() de FTS5 : du Markdown brut,
        // avec \u{1} et \u{2} autour du mot trouvé.
        assert_eq!(
            plain("## Objectif\n\nFiltrer le \u{1}VLAN\u{2} 10 :\n\n- [x] Règle **deny**"),
            "Objectif Filtrer le \u{1}VLAN\u{2} 10 : Règle deny"
        );
    }
    // --- Liens wiki de la mémoire de Claude (`render_wiki`) ---

    #[test]
    fn liens_wiki_vers_la_note() {
        let html = render_wiki(
            "Voir [[gardien-quota]], [[profil-remi|Rémi]] et [[regle#section]].",
            "/memoire/n",
        );
        assert!(
            html.contains(r#"href="/memoire/n/gardien-quota""#),
            "{html}"
        );
        assert!(html.contains(r#"href="/memoire/n/profil-remi""#));
        assert!(html.contains(">Rémi</a>"));
        assert!(html.contains(r#"href="/memoire/n/regle""#));
        assert!(html.contains(r#"class="wiki-lien""#));
    }

    #[test]
    fn lien_wiki_manquant_n_est_pas_un_lien() {
        let html = render_wiki_with("[[absente]] et [[presente]]", "/memoire/n", |s| {
            s == "presente"
        });
        assert!(html.contains(r#"<span class="wiki-manquant""#), "{html}");
        assert!(!html.contains("/memoire/n/absente"));
        assert!(html.contains("/memoire/n/presente"));
    }

    #[test]
    fn liens_wiki_ignores_dans_le_code_et_si_invalides() {
        let html = render_wiki(
            "`[[dans-code]]`

```
[[bloc]]
```

[[../evil]] [[A B]]",
            "/memoire/n",
        );
        assert!(!html.contains("href"), "{html}");
        assert!(html.contains("[[dans-code]]") && html.contains("[[bloc]]"));
        // Un lien ordinaire reste un lien ordinaire.
        let html = render_wiki("[x](https://example.com) [[a]]", "/memoire/n");
        assert!(html.contains(r#"href="https://example.com""#));
        assert!(html.contains("/memoire/n/a"));
    }

    #[test]
    fn images_distantes_deviennent_des_liens_dans_la_memoire() {
        for rendu in [
            |m: &str| render_wiki(m, "/memoire/n"),
            |m: &str| render_run(m),
        ] {
            let html = rendu(
                "![logo](https://exemple.test/p.png) ![x](//exemple.test/p.png) ![y](data:image/png;base64,AAAA) ![ok](captures/001.png)",
            );
            assert!(!html.contains("<img src=\"https:"), "{html}");
            assert!(!html.contains("<img src=\"//"), "{html}");
            assert!(!html.contains("data:"), "{html}");
            // En lien, l'adresse reste visible et cliquable, rien ne se charge.
            assert!(
                html.contains(r#"<a href="https://exemple.test/p.png""#),
                "{html}"
            );
            assert!(html.contains("[image] logo</a>"), "{html}");
            // Une image relative reste une image.
            assert!(html.contains(r#"<img src="captures/001.png""#), "{html}");
            // En HTML brut : l'adresse est retirée, l'élément ne charge rien.
            let brut = rendu(
                r#"<img src="http://exemple.test/t.gif" alt="a"><img src="HTTPS://exemple.test/u.gif"><img src=" //exemple.test/v.gif"><img src="/local.png">"#,
            );
            for banni in ["http://", "HTTPS://", "//exemple"] {
                assert!(!brut.contains(banni), "{banni} : {brut}");
            }
            assert!(brut.contains(r#"src="/local.png""#), "{brut}");
        }
        // `render` (les notes de dashu) ne change pas.
        assert!(
            render("![l](https://exemple.test/p.png)")
                .contains(r#"<img src="https://exemple.test/p.png""#)
        );
    }

    #[test]
    fn une_note_donnee_ne_montre_aucune_image() {
        let html = render_donnee(
            "# Plan\n\n![tableau](/files/12/raw#1600x1200 \"Titre\") et ![x](https://exemple.test/p.png)\n\n\
             <img src=\"/files/13/raw\" alt=\"a>b\" title='<img>' width=3> <IMG src=/files/14/thumb>\n\n\
             `<img>` [le devis](/files/15)",
        );
        for banni in ["<img", "/files/12", "/files/13", "/files/14", "src="] {
            assert!(!html.contains(banni), "{banni} : {html}");
        }
        assert_eq!(html.matches("[Image non partagée]").count(), 3, "{html}");
        assert!(
            html.contains(r#"<a href="https://exemple.test/p.png""#),
            "{html}"
        );
        assert!(
            html.contains(r#"<a href="/files/15""#) && html.contains("le devis</a>"),
            "{html}"
        );
        assert!(
            html.contains("&lt;img&gt;") && html.contains("<h1>Plan</h1>"),
            "{html}"
        );
    }

    #[test]
    fn adresses_d_image_distantes() {
        for distante in [
            "http://a/b.png",
            "https://a/b.png",
            "//a/b.png",
            "data:image/png;base64,AA",
            "  https://a/b.png",
            "\\a\\b.png",
            "javascript:x",
        ] {
            assert!(est_distante(distante), "{distante}");
        }
        for locale in [
            "b.png",
            "./b.png",
            "/b.png",
            "../b.png",
            "a/b:c.png",
            "?x=a:b",
            "#a:b",
        ] {
            assert!(!est_distante(locale), "{locale}");
        }
    }

    #[test]
    fn rendu_wiki_nettoie_comme_render() {
        let html = render_wiki(
            "<script>alert(1)</script><a class=\"btn\" href=\"javascript:alert(2)\" onclick=\"x()\">z</a> [[a]]",
            "/memoire/n",
        );
        for forbidden in ["<script", "javascript:", "onclick", r#"class="btn""#] {
            assert!(!html.contains(forbidden), "{forbidden} : {html}");
        }
        // `render` ne connaît pas les liens wiki, et ne laisse passer aucune classe sur <a>.
        let plain = render("[[a]] <a class=\"wiki-lien\" href=\"/x\">y</a>");
        assert!(!plain.contains("wiki-lien") && plain.contains("[[a]]"));
    }
}
