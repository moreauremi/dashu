//! Le contrat figé de la mémoire de Claude : types, règles et limites
//! partagés par le service (`dashu memoire`) et par l'outil de dashu.
//!
//! Rien ici ne touche au disque, au réseau ni à la base : des types, des
//! constantes et des fonctions pures. Changer un nom ou une limite change le
//! contrat des deux côtés, donc on n'y touche qu'en connaissance de cause.
//!
//! Contenu :
//! * `NoteType`, `Scope` : les types de note et les portées des jetons ;
//! * `slugify`, `valid_slug` : les règles d'identifiant (slug) d'une note ;
//! * les limites, en `pub const` ;
//! * `Frontmatter` : l'en-tête YAML d'une note, lu et écrit à la main ;
//! * les DTO (objets échangés en JSON) de l'API REST ;
//! * `rythme` : la part écoulée d'une fenêtre de quota.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------
// Limites
// ---------------------------------------------------------------------

/// Longueur maximale (en caractères) de la description d'une note : c'est
/// l'accroche de rappel, qui doit tenir sur une ligne de l'index.
pub const DESCRIPTION_MAX: usize = 200;
/// Budget par défaut (en caractères) de l'outil `contexte`.
pub const CONTEXTE_BUDGET_DEFAUT: usize = 4000;
/// Budget maximal de l'outil `contexte`.
pub const CONTEXTE_BUDGET_MAX: usize = 20000;
/// Nombre de résultats par défaut de l'outil `chercher`.
pub const CHERCHER_LIMITE_DEFAUT: usize = 8;
/// Nombre de résultats maximal de l'outil `chercher`.
pub const CHERCHER_LIMITE_MAX: usize = 30;
/// Nombre de notes au plus dans un appel de `lire`.
pub const LIRE_MAX_NOTES: usize = 10;
/// Instantanés gardés par note (historique des révisions).
pub const REVISIONS_GARDEES: usize = 50;
/// Taille maximale d'un envoi de run (`POST /api/runs`) : 50 Mio.
pub const RUN_TAILLE_MAX: u64 = 50 * 1024 * 1024;
/// Durée de conservation d'un run, en jours.
pub const RUNS_RETENTION_JOURS: i64 = 90;
/// Plafond de place pour tous les runs : 10 Gio.
pub const RUNS_QUOTA_OCTETS: u64 = 10 * 1024 * 1024 * 1024;
/// Intervalle du balayage du vault (modifications faites hors du service).
pub const RESCAN_SECONDES: u64 = 30;
/// Seuil (en %) où le gardien dit de se préparer à changer de compte.
pub const QUOTA_ALERTE: f64 = 95.0;
/// Seuil (en %) où le gardien dit de changer de compte maintenant.
pub const QUOTA_BASCULE: f64 = 98.0;
/// Taille maximale (en octets) de la réponse à `tools/list` : le service la
/// garde petite, Claude la relit à chaque session.
pub const TOOLS_LIST_MAX_OCTETS: usize = 3584;
/// Début de tout jeton de la mémoire (`mem_` + 64 caractères hexadécimaux).
pub const JETON_PREFIXE: &str = "mem_";
/// Port d'écoute du service (sur 127.0.0.1 ; `tailscale serve` fait le TLS).
pub const PORT_DEFAUT: u16 = 3100;

/// Longueur maximale d'un slug, en caractères.
pub const SLUG_MAX: usize = 64;
/// Budget minimal de l'outil `contexte`.
pub const CONTEXTE_BUDGET_MIN: usize = 500;
/// Profondeur maximale du voisinage (`chercher` avec `linked_to`).
pub const VOISINAGE_PROFONDEUR_MAX: usize = 2;
/// Taille maximale du corps d'une note, en caractères.
pub const CORPS_MAX: usize = 100_000;
/// Nombre maximal de tags par note.
pub const TAGS_MAX: usize = 20;
/// Longueur maximale d'un tag (minuscules, chiffres et tirets).
pub const TAG_LONGUEUR_MAX: usize = 32;
/// Longueur maximale d'un slug demandé à `lire` (au-delà, il ne peut pas
/// exister : inutile de chercher des « proches »).
pub const SLUG_REQUETE_MAX: usize = 100;
/// Nombre maximal de comptes distincts quand `MEMOIRE_COMPTES` n'est pas
/// réglé : un jeton « journal » volé ne peut pas inonder `contexte`.
pub const COMPTES_MAX: usize = 4;
/// Longueur maximale de la ligne de quota de `contexte`, en caractères.
pub const QUOTA_LIGNE_MAX: usize = 300;

/// Fenêtre de quota de cinq heures (valeur du champ `fenetre`).
pub const FENETRE_5H: &str = "five_hour";
/// Fenêtre de quota de sept jours (valeur du champ `fenetre`).
pub const FENETRE_7J: &str = "seven_day";
/// Durée de la fenêtre de cinq heures, en secondes.
pub const FENETRE_5H_SECS: i64 = 5 * 3600;
/// Durée de la fenêtre de sept jours, en secondes.
pub const FENETRE_7J_SECS: i64 = 7 * 24 * 3600;

/// Valeurs du champ `niveau` d'une alerte de quota.
pub const NIVEAU_PREPARER: &str = "preparer";
pub const NIVEAU_BASCULER: &str = "basculer";

// ---------------------------------------------------------------------
// Types de note
// ---------------------------------------------------------------------

/// Type d'une note. Le nom du dossier de la note dans le vault est le type :
/// `vault/<type>/<slug>.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteType {
    /// Qui est Rémi, ses goûts, ses habitudes.
    User,
    /// Une consigne ou une correction à retenir.
    Feedback,
    /// L'état d'un projet.
    Project,
    /// Une référence (où trouver quoi).
    Reference,
    /// Une décision prise, avec sa raison.
    Decision,
    /// Le journal de bord.
    Journal,
    /// Une note-index qui en rassemble d'autres.
    Index,
}

impl NoteType {
    /// Tous les types, dans l'ordre d'affichage.
    pub const ALL: [NoteType; 7] = [
        NoteType::User,
        NoteType::Feedback,
        NoteType::Project,
        NoteType::Reference,
        NoteType::Decision,
        NoteType::Journal,
        NoteType::Index,
    ];

    /// Le nom du type, tel qu'écrit dans l'en-tête et dans la base.
    pub fn as_str(self) -> &'static str {
        match self {
            NoteType::User => "user",
            NoteType::Feedback => "feedback",
            NoteType::Project => "project",
            NoteType::Reference => "reference",
            NoteType::Decision => "decision",
            NoteType::Journal => "journal",
            NoteType::Index => "index",
        }
    }

    /// Le dossier du vault qui contient les notes de ce type (le type même).
    pub fn dossier(self) -> &'static str {
        self.as_str()
    }
}

impl fmt::Display for NoteType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for NoteType {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        NoteType::ALL
            .into_iter()
            .find(|t| t.as_str() == s.trim().to_lowercase())
            .ok_or_else(|| {
                let valides: Vec<&str> = NoteType::ALL.iter().map(|t| t.as_str()).collect();
                format!(
                    "type de note inconnu « {s} » (attendu : {})",
                    valides.join(", ")
                )
            })
    }
}

// ---------------------------------------------------------------------
// Portées des jetons
// ---------------------------------------------------------------------

/// Ce qu'un jeton a le droit de faire. L'ordre compte : écriture ⊇ journal ⊇
/// lecture. `Service` est à part : il n'inclut aucune autre portée (ni n'est
/// inclus) ; il sert seulement à agir chez un locataire autre que `principal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Lit les notes, les runs et le quota.
    Lecture,
    /// Lecture, plus le dépôt des runs et des relevés de quota.
    Journal,
    /// Tout, y compris écrire, modifier et archiver des notes.
    Ecriture,
    /// Le jeton de service de dashu : un locataire non `principal`.
    Service,
}

impl Scope {
    /// Cette portée suffit-elle pour une action qui demande `needed` ?
    pub fn allows(self, needed: Scope) -> bool {
        if self == Scope::Service || needed == Scope::Service {
            return self == needed;
        }
        self >= needed
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Lecture => "lecture",
            Scope::Journal => "journal",
            Scope::Ecriture => "ecriture",
            Scope::Service => "service",
        }
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Scope {
    type Err = String;

    /// Accepte aussi « écriture » avec son accent.
    fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_lowercase().as_str() {
            "lecture" => Ok(Scope::Lecture),
            "journal" => Ok(Scope::Journal),
            "ecriture" | "écriture" => Ok(Scope::Ecriture),
            "service" => Ok(Scope::Service),
            _ => Err(format!(
                "portée inconnue « {s} » (attendu : lecture, journal, ecriture, service)"
            )),
        }
    }
}

// ---------------------------------------------------------------------
// Slugs
// ---------------------------------------------------------------------

/// Remplace une lettre accentuée par ses lettres ASCII, `None` si ce n'est
/// pas une lettre latine connue. Pas de dépendance Unicode : la table couvre
/// le français et les langues voisines.
fn sans_accent(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => "a",
        'ç' | 'ć' | 'č' => "c",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ì' | 'í' | 'î' | 'ï' | 'ī' => "i",
        'ñ' | 'ń' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => "o",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' => "u",
        'ý' | 'ÿ' => "y",
        'š' | 'ś' => "s",
        'ž' | 'ź' | 'ż' => "z",
        'œ' => "oe",
        'æ' => "ae",
        'ß' => "ss",
        _ => return None,
    })
}

/// Identifiant d'une note à partir d'un titre : minuscules, accents retirés,
/// tout ce qui n'est pas une lettre ou un chiffre devient un tiret (un seul
/// de suite, aucun au début ni à la fin), 64 caractères au plus.
/// « Profil Rémi » → « profil-remi ». Un titre sans aucune lettre ni chiffre
/// donne une chaîne vide (donc un slug invalide).
pub fn slugify(title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if let Some(plain) = sans_accent(c) {
            slug.push_str(plain);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    // Début, fin, et coupe à 64 caractères (tous ASCII ici).
    let slug = slug.trim_matches('-');
    let slug = if slug.len() > SLUG_MAX {
        slug[..SLUG_MAX].trim_end_matches('-')
    } else {
        slug
    };
    slug.to_string()
}

/// Un slug est valide s'il est tel que `slugify` le produirait : de 1 à
/// 64 caractères parmi `a-z`, `0-9` et `-`, sans tiret au début, à la fin ni
/// doublé.
pub fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= SLUG_MAX
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--")
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

// ---------------------------------------------------------------------
// En-tête YAML
// ---------------------------------------------------------------------

/// L'en-tête d'une note : le bloc YAML entre deux lignes `---`, compatible
/// avec Obsidian et avec l'ancienne mémoire de Claude Code.
///
/// Lu et écrit à la main, pour exactement ces six clés ; les autres clés sont
/// ignorées à la lecture (et donc perdues à la réécriture par le service).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frontmatter {
    #[serde(rename = "type")]
    pub note_type: NoteType,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    /// Date de création, ISO (AAAA-MM-JJ).
    #[serde(default)]
    pub created: String,
    /// Date de dernière modification, ISO (AAAA-MM-JJ).
    #[serde(default)]
    pub updated: String,
}

impl Frontmatter {
    /// Sépare l'en-tête du corps. Le corps est rendu tel quel, juste après la
    /// ligne `---` de fermeture. Erreur si l'en-tête manque, n'est pas fermé
    /// ou n'a pas de `type` valable. Une description absente donne une chaîne
    /// vide : c'est `valider` qui la refuse.
    pub fn parse(content: &str) -> Result<(Frontmatter, &str), String> {
        let content = content.strip_prefix('\u{feff}').unwrap_or(content);
        let mut lines = content.split_inclusive('\n');
        let first = lines.next().unwrap_or("");
        if first.trim_end() != "---" {
            return Err("en-tête absent : la note doit commencer par `---`".into());
        }
        let mut consumed = first.len();
        let mut header: Vec<&str> = Vec::new();
        let mut closed = false;
        for line in lines {
            consumed += line.len();
            if line.trim_end() == "---" {
                closed = true;
                break;
            }
            header.push(line.trim_end_matches(['\r', '\n']));
        }
        if !closed {
            return Err("en-tête non fermé : il manque la seconde ligne `---`".into());
        }
        let body = &content[consumed..];

        let mut note_type = None;
        let mut description = String::new();
        let mut tags = Vec::new();
        let mut pinned = false;
        let mut created = String::new();
        let mut updated = String::new();

        let mut i = 0;
        while i < header.len() {
            let line = header[i];
            i += 1;
            // Commentaires, lignes vides, éléments de liste ou sous-clés d'une
            // clé qu'on ne connaît pas : ignorés.
            if line.trim().is_empty()
                || line.trim_start().starts_with('#')
                || line.starts_with(char::is_whitespace)
                || line.starts_with('-')
            {
                continue;
            }
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "type" => note_type = Some(scalar(value).parse::<NoteType>()?),
                "description" => description = scalar(value),
                "pinned" => {
                    pinned = matches!(scalar(value).to_lowercase().as_str(), "true" | "yes");
                }
                "created" => created = scalar(value),
                "updated" => updated = scalar(value),
                "tags" => {
                    if value.is_empty() {
                        // Liste en bloc : « - tag » sur les lignes suivantes.
                        while i < header.len() {
                            let item = header[i].trim();
                            let Some(item) = item.strip_prefix('-') else {
                                break;
                            };
                            let tag = scalar(item);
                            if !tag.is_empty() {
                                tags.push(tag);
                            }
                            i += 1;
                        }
                    } else if let Some(inner) =
                        value.strip_prefix('[').and_then(|v| v.strip_suffix(']'))
                    {
                        tags = split_flow(inner)
                            .into_iter()
                            .map(|t| scalar(&t))
                            .filter(|t| !t.is_empty())
                            .collect();
                    } else {
                        // Un seul texte : des tags séparés par des virgules.
                        tags = split_flow(value)
                            .into_iter()
                            .map(|t| scalar(&t))
                            .filter(|t| !t.is_empty())
                            .collect();
                    }
                }
                _ => {}
            }
        }

        let note_type = note_type.ok_or("clé `type` manquante dans l'en-tête")?;
        Ok((
            Frontmatter {
                note_type,
                description,
                tags,
                pinned,
                created,
                updated,
            },
            body,
        ))
    }

    /// Les règles que le service impose à l'écriture : une description non
    /// vide, d'au plus `DESCRIPTION_MAX` caractères, sur une seule ligne.
    pub fn valider(&self) -> Result<(), String> {
        let description = self.description.trim();
        if description.is_empty() {
            return Err("la description est obligatoire (l'accroche de rappel)".into());
        }
        if description.chars().count() > DESCRIPTION_MAX {
            return Err(format!(
                "la description dépasse {DESCRIPTION_MAX} caractères"
            ));
        }
        if description.contains(['\n', '\r']) {
            return Err("la description tient sur une seule ligne".into());
        }
        Ok(())
    }

    /// L'en-tête seul, lignes `---` comprises.
    pub fn to_yaml(&self) -> String {
        let tags: Vec<String> = self.tags.iter().map(|t| quote_if_needed(t)).collect();
        format!(
            "---\ntype: {}\ndescription: {}\ntags: [{}]\npinned: {}\ncreated: {}\nupdated: {}\n---\n",
            self.note_type.as_str(),
            quote_if_needed(&self.description),
            tags.join(", "),
            self.pinned,
            quote_if_needed(&self.created),
            quote_if_needed(&self.updated),
        )
    }

    /// Le fichier complet : l'en-tête, puis le corps tel quel.
    pub fn to_markdown(&self, body: &str) -> String {
        let mut out = self.to_yaml();
        out.push_str(body);
        out
    }
}

/// La valeur d'un texte YAML : entre guillemets doubles (avec `\"`, `\\`,
/// `\n`, `\t`), entre guillemets simples (`''` pour une apostrophe), ou nu
/// (un commentaire ` #…` final est retiré).
fn scalar(raw: &str) -> String {
    let raw = raw.trim();
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        let mut out = String::new();
        let mut chars = raw[1..raw.len() - 1].chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        }
        out
    } else if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        raw[1..raw.len() - 1].replace("''", "'")
    } else {
        raw.split(" #").next().unwrap_or("").trim().to_string()
    }
}

/// Découpe `a, "b, c", d` sur les virgules qui ne sont pas entre guillemets.
fn split_flow(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in text.chars() {
        match quote {
            Some(q) => {
                current.push(c);
                if escaped {
                    escaped = false;
                } else if c == '\\' && q == '"' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
            }
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                current.push(c);
            }
            None if c == ',' => parts.push(std::mem::take(&mut current)),
            None => current.push(c),
        }
    }
    parts.push(current);
    parts
}

/// Écrit un texte nu s'il l'est sans ambiguïté, sinon entre guillemets
/// doubles.
fn quote_if_needed(text: &str) -> String {
    let lower = text.to_lowercase();
    let ambiguous = text.is_empty()
        || text != text.trim()
        || text.contains(['\n', '\r', '\t', '"', '\\', ','])
        || text.contains(": ")
        || text.contains(" #")
        || text.ends_with(':')
        || text.starts_with(|c: char| "-?:[]{}#&*!|>'%@`".contains(c))
        || matches!(
            lower.as_str(),
            "true" | "false" | "yes" | "no" | "null" | "~" | "on" | "off"
        );
    if !ambiguous {
        return text.to_string();
    }
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ---------------------------------------------------------------------
// DTO de l'API REST
// ---------------------------------------------------------------------

/// Une note dans une liste ou un résultat de recherche.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoteResume {
    pub slug: String,
    pub title: String,
    #[serde(rename = "type")]
    pub note_type: NoteType,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    /// Date de dernière modification, ISO.
    #[serde(default)]
    pub updated: String,
    /// Extrait autour des mots trouvés (recherche seulement).
    #[serde(default)]
    pub snippet: Option<String>,
}

/// Une note complète.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    #[serde(flatten)]
    pub resume: NoteResume,
    #[serde(default)]
    pub body_md: String,
    /// Empreinte du contenu : un `modifier` doit la rendre telle quelle.
    #[serde(default)]
    pub revision: String,
    /// Les `[[liens]]` sortants.
    #[serde(default)]
    pub liens: Vec<Lien>,
    /// Les notes qui pointent vers celle-ci.
    #[serde(default)]
    pub retroliens: Vec<Retrolien>,
}

/// Un lien sortant d'une note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lien {
    pub slug: String,
    /// Le titre de la cible, `None` si la note n'existe pas.
    #[serde(default)]
    pub title: Option<String>,
    /// Faux : lien vers une note absente (permis).
    #[serde(default)]
    pub existe: bool,
}

/// Une note qui pointe vers la note affichée.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Retrolien {
    pub slug: String,
    pub title: String,
}

/// Le graphe des notes et de leurs liens.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Graphe {
    #[serde(default)]
    pub noeuds: Vec<Noeud>,
    /// Chaque arête : `[slug de la source, slug de la cible]`.
    #[serde(default)]
    pub aretes: Vec<[String; 2]>,
}

impl Graphe {
    /// Le nombre de liens tel que le graphe les montre : les paires de notes
    /// distinctes reliées dans un sens ou dans l'autre. Un lien dans les deux
    /// sens, répété, ou d'une note vers elle-même ne compte pas deux fois (ni
    /// du tout pour ce dernier). Les liens vers une note à écrire comptent :
    /// le graphe les dessine. `frontend/js/memoire.js` applique la même règle.
    pub fn nb_liens(&self) -> usize {
        let mut paires: std::collections::HashSet<(&str, &str)> = std::collections::HashSet::new();
        for [a, b] in &self.aretes {
            if a == b {
                continue;
            }
            paires.insert(if a < b {
                (a.as_str(), b.as_str())
            } else {
                (b.as_str(), a.as_str())
            });
        }
        paires.len()
    }
}

/// Un nœud du graphe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Noeud {
    pub slug: String,
    pub title: String,
    #[serde(rename = "type")]
    pub note_type: NoteType,
    /// Nombre de liens (entrants et sortants).
    #[serde(default)]
    pub degre: u32,
    /// Note épinglée (à la main, jamais par MCP) : le graphe la dessine pleine.
    #[serde(default)]
    pub epinglee: bool,
}

/// Un run dans une liste.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunResume {
    /// `AAAA-MM-JJ/HHMMSS-agent` : le chemin du run sous `runs/`.
    pub id: String,
    /// Étiquette du compte Claude (« perso », « école »), jamais une adresse.
    #[serde(default)]
    pub compte: String,
    #[serde(default)]
    pub agent_type: String,
    #[serde(default)]
    pub modele: String,
    #[serde(default)]
    pub effort: String,
    /// La tâche confiée à l'agent.
    #[serde(default)]
    pub titre: String,
    /// `ok`, `echec`…
    #[serde(default)]
    pub statut: String,
    /// Secondes Unix UTC.
    #[serde(default)]
    pub debut: i64,
    /// Secondes Unix UTC, absent tant que le run n'est pas fini.
    #[serde(default)]
    pub fin: Option<i64>,
    /// Nombre d'appels d'outils faits par l'agent.
    #[serde(default)]
    pub outils: i64,
    #[serde(default)]
    pub tokens: i64,
    /// Les tokens du run par catégorie, lus dans sa transcription ; absent
    /// tant que le service ne l'a pas encore calculé (rattrapage).
    #[serde(default)]
    pub usage: Option<UsageTotaux>,
    /// Le même usage par (modèle, palier), pour chiffrer un run à plusieurs
    /// modèles ligne à ligne. Absent d'un service d'avant ce champ (et d'un
    /// run sans usage) : l'appelant chiffre alors les totaux (`prix::cout_run`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub usage_modeles: Vec<UsageModele>,
}

/// L'usage d'un run pour un modèle et un palier (`usage::PALIER_LONG_SEUIL`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageModele {
    /// Modèle de l'API, suivi de « (fast) » en mode rapide.
    pub modele: String,
    /// `standard` ou `long`.
    pub palier: String,
    #[serde(flatten)]
    pub usage: UsageTotaux,
}

/// Des tokens comptés par catégorie (réponses de l'API dans une
/// transcription, dédoublonnées par identifiant de message).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageTotaux {
    /// Réponses comptées.
    pub messages: i64,
    /// Entrée hors cache.
    pub entree: i64,
    /// Sortie, réflexion comprise.
    pub sortie: i64,
    /// Dont réflexion.
    pub reflexion: i64,
    /// Cache écrit pour 5 minutes.
    pub cache_5m: i64,
    /// Cache écrit pour 1 heure.
    pub cache_1h: i64,
    /// Cache lu.
    pub cache_lu: i64,
    pub recherches_web: i64,
}

/// Lignes au plus dans une réponse de `GET /api/historique`.
pub const HISTORIQUE_LIGNES_MAX: i64 = 10_000;
/// Période couverte au plus par `GET /api/historique` (et par défaut).
pub const HISTORIQUE_JOURS_MAX: i64 = 366;

/// Une ligne de `GET /api/historique` : des nombres et des étiquettes,
/// jamais de texte de tâche, de rapport ni de transcription.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoriqueLigne {
    /// Début du jour de Paris (minuit à Paris, heure d'été comprise), en
    /// secondes Unix. Avant le 13 décembre 2026, c'était un jour UTC.
    pub jour: i64,
    /// Modèle de l'API, suivi de « (fast) » en mode rapide.
    pub modele: String,
    /// `standard` ou `long` (voir `usage::PALIER_LONG_SEUIL`).
    pub palier: String,
    pub compte: String,
    pub agent: String,
    pub effort: String,
    pub statut: String,
    /// Runs distincts de la ligne (un run à deux modèles compte dans deux
    /// lignes).
    pub runs: i64,
    /// Durées cumulées des runs (secondes).
    pub duree: i64,
    pub outils: i64,
    #[serde(flatten)]
    pub usage: UsageTotaux,
}

/// La réponse de `GET /api/historique`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Historique {
    pub depuis: i64,
    pub jusqua: i64,
    pub lignes: Vec<HistoriqueLigne>,
    /// Plus de `HISTORIQUE_LIGNES_MAX` lignes : la fin est coupée.
    pub tronque: bool,
}

/// Un run complet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    #[serde(flatten)]
    pub resume: RunResume,
    /// Le rapport final de l'agent, en Markdown.
    #[serde(default)]
    pub rapport_md: String,
    /// Noms des fichiers du run (captures comprises), servis par
    /// `/api/runs/{id}/fichiers/{nom}`.
    #[serde(default)]
    pub fichiers: Vec<String>,
}

/// Un relevé de quota, envoyé par la barre d'état d'une session Claude.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuotaReleve {
    pub compte: String,
    /// `five_hour` ou `seven_day` (`FENETRE_5H`, `FENETRE_7J`).
    pub fenetre: String,
    /// Part consommée de la fenêtre, de 0 à 100.
    pub pourcentage: f64,
    /// Remise à zéro de la fenêtre, secondes Unix UTC.
    pub resets_at: i64,
}

/// L'état du quota de tous les comptes, et l'alerte éventuelle.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct QuotaEtat {
    #[serde(default)]
    pub comptes: Vec<QuotaCompte>,
    #[serde(default)]
    pub alerte: Option<Alerte>,
}

/// Le quota d'un compte : son dernier relevé pour chaque fenêtre.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuotaCompte {
    pub compte: String,
    #[serde(default)]
    pub five_hour: Option<Fenetre>,
    #[serde(default)]
    pub seven_day: Option<Fenetre>,
}

/// Dernier relevé d'une fenêtre.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fenetre {
    pub pourcentage: f64,
    pub resets_at: i64,
    /// Quand le relevé a été reçu, secondes Unix UTC.
    pub releve_at: i64,
    /// Part de la fenêtre déjà écoulée, en % (voir `rythme`) ; comparée au
    /// pourcentage, elle dit si le compte est en avance.
    #[serde(default)]
    pub rythme: Option<f64>,
}

/// Une alerte du gardien : il prévient, il ne change jamais de compte.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alerte {
    /// `preparer` (95 %) ou `basculer` (98 %).
    pub niveau: String,
    pub compte: String,
    pub fenetre: String,
    /// Le compte qui a le plus de marge, s'il y en a un.
    #[serde(default)]
    pub vers: Option<String>,
    pub message: String,
}

/// Une fenêtre de quota lue à l'instant `now`, remise à zéro reportée si
/// besoin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FenetreLue {
    /// Pourcentage effectif : 0 si la remise à zéro enregistrée est passée
    /// (aucun relevé n'est venu depuis).
    pub pourcentage: f64,
    /// Prochaine remise à zéro, toujours après `now` (sauf durée nulle).
    pub resets_at: i64,
    /// Part écoulée de la fenêtre en cours, de 0 à 100.
    pub rythme: f64,
    /// Vrai si la remise à zéro enregistrée était passée et a été reportée.
    pub reportee: bool,
}

/// L'unique lecture d'une fenêtre de quota, utilisée partout (ligne de
/// `contexte`, cumulé, compte conseillé, `/api/quota`, page Quota).
///
/// Quand `resets_at <= now`, la fenêtre a été remise à zéro sans nouveau
/// relevé : elle est **reportée** à `resets_at + k × fenetre_secs`, avec le
/// plus petit `k` qui la place après `now`, le pourcentage estimé est 0, et le
/// rythme se calcule sur cette fenêtre reportée (la part écoulée depuis la
/// vraie remise à zéro).
pub fn lire_fenetre(pourcentage: f64, resets_at: i64, now: i64, fenetre_secs: i64) -> FenetreLue {
    if fenetre_secs <= 0 {
        return FenetreLue {
            pourcentage,
            resets_at,
            rythme: 0.0,
            reportee: false,
        };
    }
    let reportee = resets_at <= now;
    let resets_at = if reportee {
        let k = (now - resets_at) / fenetre_secs + 1;
        resets_at + k * fenetre_secs
    } else {
        resets_at
    };
    let restant = (resets_at - now).clamp(0, fenetre_secs);
    let ecoule = fenetre_secs - restant;
    FenetreLue {
        pourcentage: if reportee { 0.0 } else { pourcentage },
        resets_at,
        rythme: ecoule as f64 * 100.0 / fenetre_secs as f64,
        reportee,
    }
}

/// Part de la fenêtre déjà écoulée, de 0 à 100 : une fenêtre de
/// `fenetre_secs` secondes qui se remet à zéro à `resets_at`, vue à `now`
/// (secondes Unix). Une remise à zéro passée est reportée (`lire_fenetre`).
///
/// Comparé au pourcentage consommé, c'est le « rythme » : consommer 42 %
/// quand 38 % de la fenêtre est écoulé, c'est 4 points d'avance. Le
/// pourcentage n'entre pas dans le calcul ; il est dans la signature pour
/// que l'appelant garde ses deux valeurs côte à côte.
pub fn rythme(pourcentage: f64, resets_at: i64, now: i64, fenetre_secs: i64) -> f64 {
    lire_fenetre(pourcentage, resets_at, now, fenetre_secs).rythme
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_type_round_trip() {
        for t in NoteType::ALL {
            assert_eq!(t.as_str().parse::<NoteType>().unwrap(), t);
            assert_eq!(t.dossier(), t.as_str());
            let json = serde_json::to_string(&t).unwrap();
            assert_eq!(json, format!("\"{}\"", t.as_str()));
            assert_eq!(serde_json::from_str::<NoteType>(&json).unwrap(), t);
        }
        assert_eq!(" User ".parse::<NoteType>().unwrap(), NoteType::User);
        assert!("autre".parse::<NoteType>().is_err());
    }

    #[test]
    fn slugify_rules() {
        assert_eq!(slugify("Profil Rémi"), "profil-remi");
        assert_eq!(slugify("  Œuvre  d'Été !! "), "oeuvre-d-ete");
        assert_eq!(slugify("Déjà-vu / Çà"), "deja-vu-ca");
        assert_eq!(slugify("ÉCOLE"), "ecole");
        assert_eq!(slugify("a---b"), "a-b");
        assert_eq!(slugify("---"), "");
        assert_eq!(slugify("日本"), "");
        let long = slugify(&"mot ".repeat(50));
        assert!(long.len() <= SLUG_MAX);
        assert!(valid_slug(&long));
        // La coupe ne laisse pas de tiret final.
        let cut = slugify(&format!("{} suite", "a".repeat(SLUG_MAX - 1)));
        assert_eq!(cut, "a".repeat(SLUG_MAX - 1));
    }

    #[test]
    fn slugify_is_idempotent_and_valid() {
        for title in ["Profil Rémi", "Règles d'orchestrateur", "2026 : bilan", "x"] {
            let slug = slugify(title);
            assert!(valid_slug(&slug), "{slug}");
            assert_eq!(slugify(&slug), slug);
        }
    }

    #[test]
    fn valid_slug_rules() {
        assert!(valid_slug("profil-remi"));
        assert!(valid_slug("a"));
        assert!(valid_slug("2026-12-08"));
        assert!(valid_slug(&"a".repeat(64)));
        assert!(!valid_slug(""));
        assert!(!valid_slug(&"a".repeat(81)));
        assert!(!valid_slug("-a"));
        assert!(!valid_slug("a-"));
        assert!(!valid_slug("a--b"));
        assert!(!valid_slug("A"));
        assert!(!valid_slug("é"));
        assert!(!valid_slug("a b"));
        assert!(!valid_slug("../x"));
        assert!(!valid_slug("a/b"));
    }

    #[test]
    fn limits_are_consistent() {
        const { assert!(CONTEXTE_BUDGET_DEFAUT <= CONTEXTE_BUDGET_MAX) };
        const { assert!(CHERCHER_LIMITE_DEFAUT <= CHERCHER_LIMITE_MAX) };
        const { assert!(QUOTA_ALERTE < QUOTA_BASCULE) };
        assert_eq!(RUN_TAILLE_MAX, 52_428_800);
        assert_eq!(RUNS_QUOTA_OCTETS, 10_737_418_240);
        assert!(JETON_PREFIXE.ends_with('_'));
    }

    #[test]
    fn scope_ordering() {
        assert!(Scope::Ecriture.allows(Scope::Journal));
        assert!(Scope::Ecriture.allows(Scope::Lecture));
        assert!(Scope::Ecriture.allows(Scope::Ecriture));
        assert!(Scope::Journal.allows(Scope::Lecture));
        assert!(Scope::Journal.allows(Scope::Journal));
        assert!(!Scope::Journal.allows(Scope::Ecriture));
        assert!(Scope::Lecture.allows(Scope::Lecture));
        assert!(!Scope::Lecture.allows(Scope::Journal));
        assert!(!Scope::Lecture.allows(Scope::Ecriture));
        // `service` n'inclut rien et n'est inclus par rien.
        assert!(Scope::Service.allows(Scope::Service));
        for autre in [Scope::Lecture, Scope::Journal, Scope::Ecriture] {
            assert!(!Scope::Service.allows(autre));
            assert!(!autre.allows(Scope::Service));
        }
        assert_eq!("service".parse::<Scope>().unwrap(), Scope::Service);
        assert_eq!("écriture".parse::<Scope>().unwrap(), Scope::Ecriture);
        assert_eq!("journal".parse::<Scope>().unwrap(), Scope::Journal);
        assert!("admin".parse::<Scope>().is_err());
        assert_eq!(
            serde_json::to_string(&Scope::Ecriture).unwrap(),
            "\"ecriture\""
        );
    }

    fn sample() -> Frontmatter {
        Frontmatter {
            note_type: NoteType::Feedback,
            description: "Réponses courtes, sans emoji".into(),
            tags: vec!["style".into(), "règles".into()],
            pinned: true,
            created: "2026-12-01".into(),
            updated: "2026-12-08".into(),
        }
    }

    #[test]
    fn frontmatter_round_trip() {
        let fm = sample();
        let text = fm.to_markdown("# Titre\n\nCorps.\n");
        let (back, body) = Frontmatter::parse(&text).unwrap();
        assert_eq!(back, fm);
        assert_eq!(body, "# Titre\n\nCorps.\n");
    }

    #[test]
    fn frontmatter_round_trip_awkward_values() {
        let fm = Frontmatter {
            note_type: NoteType::Decision,
            description: "Choix : \"SQLite\" # pas Postgres \\ fin".into(),
            tags: vec!["a, b".into(), "true".into(), "x:y".into(), "ok".into()],
            pinned: false,
            created: String::new(),
            updated: "2026-12-08".into(),
        };
        let text = fm.to_markdown("");
        let (back, body) = Frontmatter::parse(&text).unwrap();
        assert_eq!(back, fm);
        assert_eq!(body, "");

        for description in [
            "",
            " espace",
            "oui: non",
            "- tiret",
            "null",
            "l'apostrophe",
            "é",
        ] {
            let fm = Frontmatter {
                description: description.into(),
                ..sample()
            };
            let (back, _) = Frontmatter::parse(&fm.to_yaml()).unwrap();
            assert_eq!(back.description, description, "{description:?}");
        }
    }

    #[test]
    fn frontmatter_empty_tags() {
        let fm = Frontmatter {
            tags: vec![],
            ..sample()
        };
        let (back, _) = Frontmatter::parse(&fm.to_yaml()).unwrap();
        assert!(back.tags.is_empty());
    }

    #[test]
    fn frontmatter_reads_obsidian_and_claude_code_styles() {
        let text = "---\r\nname: profil\r\ntype: user\r\ndescription: 'Qui est Rémi, l''utilisateur'\r\ntags:\r\n  - perso\r\n  - \"école\"\r\naliases:\r\n  - autre\r\npinned: yes\r\nupdated: 2026-12-08  # hier\r\ncssclasses: [a, b]\r\n---\r\nCorps\r\n";
        let (fm, body) = Frontmatter::parse(text).unwrap();
        assert_eq!(fm.note_type, NoteType::User);
        assert_eq!(fm.description, "Qui est Rémi, l'utilisateur");
        assert_eq!(fm.tags, vec!["perso", "école"]);
        assert!(fm.pinned);
        assert_eq!(fm.created, "");
        assert_eq!(fm.updated, "2026-12-08");
        assert_eq!(body, "Corps\r\n");
    }

    #[test]
    fn frontmatter_tags_as_plain_text_and_flow() {
        let (fm, _) = Frontmatter::parse("---\ntype: project\ntags: a, b\n---\n").unwrap();
        assert_eq!(fm.tags, vec!["a", "b"]);
        let (fm, _) = Frontmatter::parse("---\ntype: project\ntags: [\"a, b\", c]\n---\n").unwrap();
        assert_eq!(fm.tags, vec!["a, b", "c"]);
        let (fm, _) = Frontmatter::parse("---\ntype: project\ntags: []\n---\n").unwrap();
        assert!(fm.tags.is_empty());
    }

    #[test]
    fn frontmatter_errors() {
        assert!(Frontmatter::parse("pas d'en-tête").is_err());
        assert!(Frontmatter::parse("---\ntype: user\n").is_err());
        assert!(Frontmatter::parse("---\ndescription: x\n---\n").is_err());
        assert!(Frontmatter::parse("---\ntype: inconnu\n---\n").is_err());
    }

    #[test]
    fn frontmatter_body_keeps_later_fences() {
        let text = "---\ntype: user\n---\nA\n---\nB\n";
        let (_, body) = Frontmatter::parse(text).unwrap();
        assert_eq!(body, "A\n---\nB\n");
    }

    #[test]
    fn frontmatter_validation() {
        assert!(sample().valider().is_ok());
        let vide = Frontmatter {
            description: "  ".into(),
            ..sample()
        };
        assert!(vide.valider().is_err());
        let longue = Frontmatter {
            description: "a".repeat(DESCRIPTION_MAX + 1),
            ..sample()
        };
        assert!(longue.valider().is_err());
        let limite = Frontmatter {
            description: "é".repeat(DESCRIPTION_MAX),
            ..sample()
        };
        assert!(limite.valider().is_ok());
        let lignes = Frontmatter {
            description: "a\nb".into(),
            ..sample()
        };
        assert!(lignes.valider().is_err());
    }

    #[test]
    fn dto_tolerate_missing_fields() {
        let note: NoteResume =
            serde_json::from_str(r#"{"slug":"a","title":"A","type":"user"}"#).unwrap();
        assert_eq!(note.note_type, NoteType::User);
        assert!(note.tags.is_empty() && !note.pinned && note.snippet.is_none());

        let full: Note = serde_json::from_str(
            r#"{"slug":"a","title":"A","type":"project","body_md":"x","revision":"r",
                "liens":[{"slug":"b"}],"retroliens":[{"slug":"c","title":"C"}],"inconnu":1}"#,
        )
        .unwrap();
        assert_eq!(full.resume.slug, "a");
        assert_eq!(full.liens[0].title, None);
        assert!(!full.liens[0].existe);

        let graphe: Graphe = serde_json::from_str("{}").unwrap();
        assert!(graphe.noeuds.is_empty() && graphe.aretes.is_empty());
        assert_eq!(graphe.nb_liens(), 0);

        // Un lien dans les deux sens, répété ou vers soi-même ne compte qu'une fois.
        let graphe: Graphe = serde_json::from_str(
            r#"{"aretes": [["a","b"],["b","a"],["a","b"],["a","a"],["a","absente"],["c","a"]]}"#,
        )
        .unwrap();
        assert_eq!(graphe.nb_liens(), 3);

        let etat: QuotaEtat = serde_json::from_str("{}").unwrap();
        assert!(etat.comptes.is_empty() && etat.alerte.is_none());
        let compte: QuotaCompte = serde_json::from_str(r#"{"compte":"perso"}"#).unwrap();
        assert!(compte.five_hour.is_none() && compte.seven_day.is_none());

        let run: Run = serde_json::from_str(r#"{"id":"2026-12-08/101500-agent"}"#).unwrap();
        assert_eq!(run.resume.fin, None);
        assert!(run.fichiers.is_empty());
    }

    #[test]
    fn dto_serialize_flat() {
        let note = Note {
            resume: NoteResume {
                slug: "a".into(),
                title: "A".into(),
                note_type: NoteType::Index,
                description: "d".into(),
                tags: vec![],
                pinned: false,
                updated: "2026-12-08".into(),
                snippet: None,
            },
            body_md: "corps".into(),
            revision: "abc".into(),
            liens: vec![Lien {
                slug: "b".into(),
                title: None,
                existe: false,
            }],
            retroliens: vec![],
        };
        let json = serde_json::to_value(&note).unwrap();
        assert_eq!(json["slug"], "a");
        assert_eq!(json["type"], "index");
        assert_eq!(json["body_md"], "corps");
        let back: Note = serde_json::from_value(json).unwrap();
        assert_eq!(back, note);
    }

    #[test]
    fn rythme_is_elapsed_share() {
        let semaine = FENETRE_7J_SECS;
        // Remise à zéro dans 7 jours : la fenêtre vient de commencer.
        assert_eq!(rythme(10.0, 1_000 + semaine, 1_000, semaine), 0.0);
        // Il reste la moitié.
        let moitie = rythme(10.0, 1_000 + semaine / 2, 1_000, semaine);
        assert!((moitie - 50.0).abs() < 1e-9);
        // Il reste 62 % de la fenêtre de 5 h : 38 % écoulés.
        let cinq = FENETRE_5H_SECS;
        let reste = cinq * 62 / 100;
        let r = rythme(0.0, 5_000 + reste, 5_000, cinq);
        assert!((r - 38.0).abs() < 1e-9);
        // Remise à zéro dépassée : fenêtre reportée, pile à la remise à zéro
        // la nouvelle fenêtre commence (0 %).
        assert_eq!(rythme(10.0, 1_000, 1_000, semaine), 0.0);
        // Dépassée de 500 s : 500 s écoulées de la nouvelle fenêtre.
        let r = rythme(10.0, 500, 1_000, semaine);
        assert!((r - 500.0 * 100.0 / semaine as f64).abs() < 1e-9);
        // Remise à zéro plus loin qu'une fenêtre (horloge décalée) : borné.
        assert_eq!(rythme(10.0, 1_000 + 2 * semaine, 1_000, semaine), 0.0);
        // Durée absurde.
        assert_eq!(rythme(10.0, 2_000, 1_000, 0), 0.0);
    }
}
