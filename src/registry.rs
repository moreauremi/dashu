//! Registre des outils (SPEC, « Outils par espace »).
//!
//! Un outil est une entrée de la barre latérale : Accueil, Notes, Fichiers…
//! À l'écran, c'est le seul mot : « module » ne se dit que dans le code. La
//! page `/tools` s'y appelle « Convertir ».
//! [`TOOLS`] les déclare tous, une seule fois. La barre latérale, la barre de
//! commandes (`/go`), la barre de raccourcis du téléphone, les réglages de
//! chaque espace et l'API en sont tirés : ajouter un outil, c'est ajouter une
//! entrée ici, plus ses pages.
//!
//! Chaque compte choisit, espace par espace, les outils affichés (table
//! `space_tools`). Pas de ligne : la valeur par défaut de l'entrée. C'est un
//! réglage d'affichage, pas une permission : aucun droit d'accès n'en dépend.
//!
//! La table `tool_grants` a deux sens, selon l'accès de l'outil : pour un outil
//! `Autorises`, une ligne l'accorde au compte (`dashu tools grant`) ; pour un
//! outil `Tous`, une ligne **inverse** son défaut `actif_par_defaut` pour tout
//! le compte (Réglages › Outils) : elle coupe un outil actif par défaut, elle
//! active un module éteint par défaut (le Journal). Sans ligne, un outil `Tous`
//! reste affiché sauf `actif_par_defaut: false` : aucune migration, rien ne
//! change pour les comptes existants. Exception : Tableaux est allumé d'office
//! pour un compte d'école (affiché dans un espace de classe), voir [`granted`].

use axum::response::Response;
use sqlx::SqlitePool;

use crate::AppState;
use crate::web::AppResult;

/// Qui a accès à un outil ou à un module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acces {
    /// Tous les comptes.
    Tous,
    /// Les comptes que l'administrateur autorise (`dashu tools grant`).
    Autorises,
    /// L'administrateur seul. Aucun outil du registre ne l'est encore : les
    /// outils d'administrateur (Portfolio, Validation) ont leurs propres pages.
    Admin,
}

impl Acces {
    /// Le libellé de la carte « Installé sur ce serveur » (Réglages › Instance).
    pub fn libelle(self) -> &'static str {
        match self {
            Acces::Tous => "Tous les comptes",
            Acces::Autorises => "Comptes autorisés",
            Acces::Admin => "Administrateur",
        }
    }
}

impl Tool {
    /// Nom dans les listes de pages (barre latérale, Plus), où la place permet de dire de quoi il s'agit.
    pub fn nom_long(&self) -> &'static str {
        match self.id {
            "tools" => "Convertir un fichier",
            _ if onglet_alternance(self) => "Alternance",
            _ => self.name,
        }
    }
}

/// Un outil de la barre latérale.
#[derive(Debug, PartialEq, Eq)]
pub struct Tool {
    /// Identifiant fixe : enregistré en base, employé par l'API. C'est aussi
    /// l'entrée de menu mise en avant (`Shell::nav`).
    pub id: &'static str,
    /// Nom affiché.
    pub name: &'static str,
    /// Icône du sprite (`static/icons.svg`).
    pub icon: &'static str,
    /// Adresse de la page, sans l'espace.
    pub route: &'static str,
    /// L'adresse prend l'espace en préfixe (`/e/ecole/notes`). L'onglet Outils
    /// ne le prend pas : il vaut pour tous les espaces.
    pub scoped: bool,
    /// Raccourci clavier (`g n`), vide s'il n'y en a pas.
    pub key: &'static str,
    /// Mot de `/go` dans la barre de commandes, et ses autres formes.
    pub command: &'static str,
    pub aliases: &'static [&'static str],
    /// Affiché tant que le compte n'a rien réglé dans l'espace.
    pub default_shown: bool,
    /// Faux pour l'accueil de l'espace, qui reste toujours.
    pub maskable: bool,
    /// Qui y a accès. `Autorises` : les comptes de `tool_grants`.
    pub acces: Acces,
    /// Outil `Tous` : actif chez un compte sans ligne `tool_grants`. Faux pour
    /// un module que chaque compte allume lui-même (Réglages › Outils) ; sans
    /// effet pour `Autorises` et `Admin`.
    pub actif_par_defaut: bool,
    /// Module en avant-première : un outil réservé (`Autorises`) ouvert aux
    /// abonnés Ultra (`abonnement::Niveau`), en plus des comptes autorisés à
    /// la main.
    pub avant_premiere: bool,
}

/// Tous les outils, dans l'ordre de la barre latérale.
pub const TOOLS: &[Tool] = &[
    Tool {
        id: "dashboard",
        name: "Accueil",
        icon: "dashboard",
        route: "/",
        scoped: true,
        key: "g d",
        command: "accueil",
        aliases: &["dashboard"],
        default_shown: true,
        maskable: false,
        acces: Acces::Tous,
        actif_par_defaut: true,
        avant_premiere: false,
    },
    Tool {
        id: "tasks",
        name: "Tâches",
        icon: "tasks",
        route: "/tasks",
        scoped: true,
        key: "g t",
        command: "tâches",
        aliases: &["tasks", "kanban"],
        default_shown: true,
        maskable: true,
        acces: Acces::Tous,
        actif_par_defaut: true,
        avant_premiere: false,
    },
    Tool {
        id: "notes",
        name: "Notes",
        icon: "notes",
        route: "/notes",
        scoped: true,
        key: "g n",
        command: "notes",
        aliases: &[],
        default_shown: true,
        maskable: true,
        acces: Acces::Tous,
        actif_par_defaut: true,
        avant_premiere: false,
    },
    Tool {
        id: "files",
        name: "Fichiers",
        icon: "files",
        route: "/files",
        scoped: true,
        key: "g f",
        command: "fichiers",
        aliases: &["files"],
        default_shown: true,
        maskable: true,
        acces: Acces::Tous,
        actif_par_defaut: true,
        avant_premiere: false,
    },
    Tool {
        id: "calendar",
        name: "Agenda",
        icon: "calendar",
        route: "/calendar",
        scoped: true,
        key: "g c",
        command: "agenda",
        aliases: &["calendar", "calendrier"],
        default_shown: true,
        maskable: true,
        acces: Acces::Tous,
        actif_par_defaut: true,
        avant_premiere: false,
    },
    Tool {
        id: "tools",
        name: "Convertir",
        icon: "tools",
        route: "/tools",
        scoped: false,
        key: "g o",
        command: "convertir",
        aliases: &["outils", "tools"],
        default_shown: true,
        maskable: true,
        acces: Acces::Tous,
        actif_par_defaut: true,
        avant_premiere: false,
    },
    // Réservé : seulement pour les comptes autorisés par `dashu tools grant`,
    // et masqué tant qu'on ne l'affiche pas dans un espace (src/onelife).
    Tool {
        id: "1life",
        name: "1Life",
        icon: "1life",
        route: "/1life",
        scoped: true,
        key: "",
        command: "1life",
        aliases: &["onelife"],
        default_shown: false,
        maskable: true,
        acces: Acces::Autorises,
        actif_par_defaut: true,
        avant_premiere: false,
    },
    // Réservé et à l'essai (src/reunion.rs) : affiché dès l'autorisation, la
    // commande suffit.
    Tool {
        id: "reunion",
        name: "Réunion",
        icon: "mic",
        route: "/reunion",
        scoped: true,
        key: "",
        command: "réunion",
        aliases: &["reunion"],
        default_shown: true,
        maskable: true,
        acces: Acces::Autorises,
        actif_par_defaut: true,
        avant_premiere: false,
    },
    // Réservé aussi : la mémoire de Claude, en lecture seule (src/memoire).
    // Pas d'espace dans l'adresse : la mémoire est commune à tous les espaces.
    Tool {
        id: "memoire",
        name: "Mémoire",
        icon: "brain",
        route: "/memoire",
        scoped: false,
        key: "",
        command: "mémoire",
        aliases: &["cerveau", "vault"],
        default_shown: false,
        maskable: true,
        acces: Acces::Autorises,
        actif_par_defaut: true,
        avant_premiere: false,
    },
    // Module que chaque compte allume lui-même (Réglages › Outils) : éteint
    // tant qu'il n'a pas de ligne `tool_grants`. Personnel, sans espace dans
    // l'adresse (src/journal).
    Tool {
        id: "journal",
        name: "Journal",
        icon: "work",
        route: "/journal",
        scoped: false,
        key: "",
        command: "journal",
        aliases: &["alternance"],
        default_shown: true,
        maskable: true,
        acces: Acces::Tous,
        actif_par_defaut: false,
        avant_premiere: false,
    },
    // Même moule que le Journal : éteint tant que le compte ne l'a pas allumé,
    // personnel, sans espace dans l'adresse (src/candidatures).
    Tool {
        id: "candidatures",
        name: "Candidatures",
        icon: "work",
        route: "/candidatures",
        scoped: false,
        key: "",
        command: "candidatures",
        // Le Journal passe devant (premier trouvé) ; seul, Candidatures répond.
        aliases: &["alternance", "stages", "offres"],
        default_shown: true,
        maskable: true,
        acces: Acces::Tous,
        actif_par_defaut: false,
        avant_premiere: false,
    },
    // Module éteint par défaut, comme le Journal : séances de travail et bilan
    // de la semaine, personnels (src/minuteur).
    Tool {
        id: "minuteur",
        name: "Minuteur",
        icon: "clock",
        route: "/minuteur",
        scoped: false,
        key: "",
        command: "minuteur",
        aliases: &["pomodoro", "focus"],
        default_shown: true,
        maskable: true,
        acces: Acces::Tous,
        actif_par_defaut: false,
        avant_premiere: false,
    },
    // Autre module éteint par défaut, par espace cette fois : les paquets de
    // fiches se partagent comme les notes (src/revisions).
    Tool {
        id: "revisions",
        name: "Révisions",
        icon: "school",
        route: "/revisions",
        scoped: true,
        key: "",
        command: "révisions",
        aliases: &["fiches", "reviser"],
        default_shown: true,
        maskable: true,
        acces: Acces::Tous,
        actif_par_defaut: false,
        avant_premiere: false,
    },
    // Tableaux blancs, par espace et partagés comme les notes (src/tableaux).
    Tool {
        id: "tableaux",
        name: "Tableaux",
        icon: "whiteboard",
        route: "/tableaux",
        scoped: true,
        key: "",
        command: "tableaux",
        aliases: &["canvas", "whiteboard", "dessin"],
        default_shown: true,
        maskable: true,
        acces: Acces::Tous,
        actif_par_defaut: false,
        avant_premiere: false,
    },
];

/// Les deux onglets d'« Alternance » : un seul outil à l'écran (une ligne du
/// menu, un interrupteur), deux entrées du registre. Identifiants, adresses,
/// droits et réglages restent ceux de chacun : un onglet coupé reste coupé.
pub const ALTERNANCE: [&str; 2] = ["journal", "candidatures"];

/// Cet outil est un onglet d'Alternance (pour les gabarits aussi).
pub fn onglet_alternance(tool: &Tool) -> bool {
    ALTERNANCE.contains(&tool.id)
}

/// Message montré quand on ouvre l'adresse d'un outil masqué.
pub const HIDDEN: &str = "Cet outil est masqué dans cet espace.";

/// L'outil qui porte cet identifiant.
pub fn get(id: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.id == id)
}

/// L'outil dont la page est à cette adresse (sans l'espace, ni paramètres).
pub fn at(path: &str) -> Option<&'static Tool> {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    TOOLS.iter().find(|t| t.route == path)
}

/// Ce qu'un compte voit des outils dans un espace : ceux qu'il peut régler
/// (les réservés seulement s'il y est autorisé) et ceux qu'il affiche.
#[derive(Debug, Clone, Default)]
pub struct Shown {
    /// Outils réglables par ce compte, dans l'ordre du registre, chacun avec
    /// son état (affiché ou non).
    pub tools: Vec<(&'static Tool, bool)>,
    /// Outils `Tous` que le compte a coupés (voir [`cut_of`]).
    pub cut: Vec<&'static str>,
}

impl Shown {
    /// Réglage d'un compte, d'après ses lignes de `space_tools` et de
    /// `tool_grants` (`granted`) : chaque outil du registre, sa ligne s'il en a
    /// une, sinon sa valeur par défaut. Un outil `Tous` coupé par le compte
    /// n'y figure pas.
    pub fn from_rows(rows: &[(String, bool)], granted: &[String]) -> Self {
        let cut = cut_of(granted);
        let tools = TOOLS
            .iter()
            .filter(|t| match t.acces {
                Acces::Tous => !cut.contains(&t.id),
                Acces::Autorises => granted.iter().any(|g| g == t.id),
                // raccourci : fermé à tous ici, faute d'outil Admin ; à brancher
                // sur `is_admin` quand il y en aura un.
                Acces::Admin => false,
            })
            .map(|t| {
                let stored = rows.iter().find(|(id, _)| id == t.id).map(|(_, s)| *s);
                let shown = !t.maskable || stored.unwrap_or(t.default_shown);
                (t, shown)
            })
            .collect();
        Self { tools, cut }
    }

    /// Le compte a coupé ce module (Réglages › Outils).
    pub fn is_cut(&self, id: &str) -> bool {
        self.cut.contains(&id)
    }

    /// Outils affichés, dans l'ordre du registre. Convertir s'ouvre depuis
    /// Fichiers et n'a de ligne (donc d'interrupteur par espace) que là où
    /// Fichiers est masqué : ailleurs, un ancien « masqué » ne compte plus.
    pub fn visible(&self) -> impl Iterator<Item = &'static Tool> + '_ {
        let fichiers = self.tools.iter().any(|(t, s)| t.id == "files" && *s);
        self.tools
            .iter()
            .filter(move |(t, s)| *s || (t.id == "tools" && fichiers))
            .map(|(t, _)| *t)
    }

    /// L'outil est affiché. Faux pour un outil inconnu ou réservé à d'autres.
    pub fn is_shown(&self, id: &str) -> bool {
        self.visible().any(|t| t.id == id)
    }

    /// Fichiers est masqué ou coupé, mais Notes affiché : la page de Fichiers
    /// s'ouvre quand même, sur les notes seules. C'est leur seule liste.
    pub fn notes_seules(&self) -> bool {
        self.is_shown("notes") && !self.is_shown("files")
    }

    /// Le compte peut régler cet outil : il existe, et s'il est réservé, le
    /// compte y est autorisé. Un outil réservé à d'autres répond comme un
    /// outil inconnu.
    pub fn tool(&self, id: &str) -> Option<&'static Tool> {
        self.tools.iter().map(|(t, _)| *t).find(|t| t.id == id)
    }
}

/// Réglage d'un compte dans un espace. La mémoire de Claude n'existe que si
/// `MEMOIRE_URL` et `MEMOIRE_TOKEN` sont réglés : sans eux, même un compte
/// autorisé ne la voit ni dans la barre latérale, ni dans `/go`, ni dans la
/// barre du téléphone, ni dans les réglages des espaces.
pub async fn load(state: &AppState, user_id: i64, space_id: i64) -> AppResult<Shown> {
    let db = &state.db;
    let rows = sqlx::query!(
        r#"SELECT tool, shown AS "shown!: bool" FROM space_tools
           WHERE user_id = ? AND space_id = ?"#,
        user_id,
        space_id
    )
    .fetch_all(db)
    .await?;
    let rows: Vec<(String, bool)> = rows.into_iter().map(|r| (r.tool, r.shown)).collect();
    let (mut granted, d_office) = granted_detail(db, user_id).await?;
    // Sans jeton service, seul l'administrateur a la mémoire : la page
    // répondrait 404 aux autres (`memoire::pages::enter`).
    let fermee = match &state.memoire {
        None => true,
        Some(m) => !m.ouverte() && !crate::settings::instance::is_admin(db, user_id).await?,
    };
    if fermee {
        granted.retain(|g| g != "memoire");
    }
    let mut shown = Shown::from_rows(&rows, &granted);
    // Tableaux allumé d'office : affiché dans un espace de classe (partagé, d'un propriétaire d'école), pas ailleurs
    // (Perso…). Un choix par espace (`space_tools`) l'emporte toujours.
    if d_office && !rows.iter().any(|(tool, _)| tool == "tableaux") && !classe(db, space_id).await?
    {
        for (tool, affiche) in &mut shown.tools {
            if tool.id == "tableaux" {
                *affiche = false;
            }
        }
    }
    Ok(shown)
}

/// L'espace est partagé (il a des membres) et son propriétaire est un compte d'école.
async fn classe(db: &SqlitePool, space_id: i64) -> Result<bool, sqlx::Error> {
    let classe: Option<bool> = sqlx::query_scalar(
        "SELECT o.organisation_id IS NOT NULL AND EXISTS (SELECT 1 FROM space_members m WHERE m.space_id = s.id)
         FROM spaces s JOIN users o ON o.id = s.user_id WHERE s.id = ?",
    )
    .bind(space_id)
    .fetch_optional(db)
    .await?;
    Ok(classe.unwrap_or(false))
}

/// Un outil `Tous` est coupé quand l'état « le compte a une ligne » (`a`) est
/// celui du défaut : une ligne inverse `actif_par_defaut`. C'est la seule
/// définition de « module coupé ».
pub fn is_cut(tool: &Tool, a: bool) -> bool {
    tool.acces == Acces::Tous && tool.maskable && a == tool.actif_par_defaut
}

/// Les outils `Tous` que ces lignes de `tool_grants` coupent : barre latérale,
/// adresses, API REST, connecteur MCP, dashboard, barre de commandes et rappels
/// la suivent.
pub fn cut_of(granted: &[String]) -> Vec<&'static str> {
    TOOLS
        .iter()
        .filter(|t| is_cut(t, granted.iter().any(|g| g == t.id)))
        .map(|t| t.id)
        .collect()
}

/// Les modules que ce compte a coupés.
pub async fn cut(db: &SqlitePool, user_id: i64) -> Result<Vec<&'static str>, sqlx::Error> {
    Ok(cut_of(&granted(db, user_id).await?))
}

/// Le module dont dépend cette adresse (sans l'espace ni `/api/v1`), pour
/// fermer d'un coup toutes les routes d'un module coupé : pages, écritures,
/// fragments, API REST. Les adresses d'un module partagent son premier
/// segment, sauf les dossiers, les destinations et les conversions (Fichiers)
/// les événements (Agenda) et les fragments `/widgets/<type>` (module du widget).
pub fn module_of_path(path: &str) -> Option<&'static str> {
    let mut segments = path.split(['?', '#']).next()?.split('/').skip(1);
    match segments.next()? {
        "folders" | "destinations" | "jobs" => Some("files"),
        "events" => Some("calendar"),
        "widgets" => crate::dashboard::layout::kind(segments.next()?)?.module,
        first => TOOLS
            .iter()
            .find(|t| {
                t.acces == Acces::Tous && t.maskable && t.route.trim_start_matches('/') == first
            })
            .map(|t| t.id),
    }
}

/// Les lignes de `tool_grants` du compte : outils réservés accordés, outils
/// `Tous` coupés (voir l'en-tête du module). Un compte d'organisation n'a
/// jamais d'outil réservé (Mémoire, 1Life : ses données partiraient hors de
/// ce que l'école a accepté), même avec une ligne posée à la main : c'est le
/// seul endroit qui le décide (barre latérale, `/go`, pages, MCP, API).
pub async fn granted(db: &SqlitePool, user_id: i64) -> Result<Vec<String>, sqlx::Error> {
    Ok(granted_detail(db, user_id).await?.0)
}

/// Ligne de `tool_grants` qui retient qu'un compte d'école a coupé Tableaux lui-même : sans elle, « pas de ligne »
/// voudrait dire « jamais touché ». Elle n'est jamais rendue par [`granted`] ni listée (`dashu tools`).
const TABLEAUX_COUPE: &str = "tableaux:coupe";

/// Ligne de `tool_grants` qui retient que le compte a vu où sont passées ses
/// notes (le bandeau de Fichiers). Jamais rendue par [`granted`] non plus.
const NOTES_DEPLACEES: &str = "notes:deplacees";

/// Retient le passage du bandeau. Vrai la première fois seulement.
pub async fn noter_notes_deplacees(db: &SqlitePool, user: i64) -> Result<bool, sqlx::Error> {
    put_row(db, user, NOTES_DEPLACEES).await
}

/// [`granted`], et si Tableaux n'est allumé que d'office : compte d'école sans ligne `tableaux` ni coupure retenue
/// (voir [`load`]). Un compte d'école voit Tableaux sans réglage ; un compte qui l'a coupé (`TABLEAUX_COUPE`) ou qui
/// a déjà sa ligne garde son choix ; un compte sans école, ou qui la quitte, retrouve la règle commune.
async fn granted_detail(db: &SqlitePool, user_id: i64) -> Result<(Vec<String>, bool), sqlx::Error> {
    let ecole = crate::organisations::du_compte(db, user_id)
        .await?
        .is_some();
    let rows = sqlx::query!(
        r#"SELECT g.tool, u.organisation_id IS NOT NULL AS "organisation!: bool"
           FROM tool_grants g JOIN users u ON u.id = g.user_id
           WHERE g.user_id = ?"#,
        user_id
    )
    .fetch_all(db)
    .await?;
    let coupe = rows.iter().any(|r| r.tool == TABLEAUX_COUPE);
    let mut granted: Vec<String> = rows
        .into_iter()
        .filter(|r| ![TABLEAUX_COUPE, NOTES_DEPLACEES].contains(&r.tool.as_str()))
        .filter(|r| !(r.organisation && get(&r.tool).is_none_or(|t| t.acces != Acces::Tous)))
        .map(|r| r.tool)
        .collect();
    let d_office = ecole && !coupe && !granted.iter().any(|g| g == "tableaux");
    if d_office {
        granted.push("tableaux".to_string());
    }
    let niveau = crate::abonnement::niveau(db, user_id).await?;
    for id in par_niveau(TOOLS, niveau) {
        if !granted.iter().any(|g| g == id) {
            granted.push(id.to_string());
        }
    }
    Ok((granted, d_office))
}

/// Les outils réservés qu'ouvre un niveau d'abonnement : Ultra ouvre la
/// Mémoire et les modules en avant-première. Un compte d'école n'est jamais
/// abonné (`abonnement::payer`), donc toujours Basic.
fn par_niveau(tools: &[Tool], niveau: crate::abonnement::Niveau) -> Vec<&'static str> {
    tools
        .iter()
        .filter(|t| t.acces == Acces::Autorises && niveau.ultra())
        .filter(|t| t.id == "memoire" || t.avant_premiere)
        .map(|t| t.id)
        .collect()
}

// ---------------------------------------------------------------------
// Autorisations des outils réservés : `dashu tools list|grant|revoke`.
// Seule la ligne de commande, sur le serveur, les appelle : aucune route.
// ---------------------------------------------------------------------

/// Le droit au connecteur Claude et à l'API (`abonnement::api_permise`) :
/// une ligne de `tool_grants` comme un outil réservé, sans entrée au registre.
pub const DROIT_API: &str = "api";

/// L'identifiant de l'outil réservé (ou de [`DROIT_API`]), ou un message
/// d'erreur.
fn reserved(id: &str) -> anyhow::Result<&'static str> {
    match get(id) {
        _ if id == DROIT_API => Ok(DROIT_API),
        Some(tool) if tool.acces == Acces::Autorises => Ok(tool.id),
        Some(_) => anyhow::bail!("{id} n'est pas un outil réservé : son accès ne s'accorde pas"),
        None => {
            let known: Vec<&str> = TOOLS
                .iter()
                .filter(|t| t.acces == Acces::Autorises)
                .map(|t| t.id)
                .collect();
            anyhow::bail!(
                "outil réservé inconnu : {id} (outils réservés : {}, {DROIT_API})",
                known.join(", ")
            )
        }
    }
}

/// Numéro du compte qui porte cette adresse, et s'il est d'une organisation,
/// ou un message d'erreur.
async fn account(db: &SqlitePool, email: &str) -> anyhow::Result<(i64, bool)> {
    // La colonne compare sans tenir compte des majuscules (COLLATE NOCASE).
    let email = email.trim();
    sqlx::query!(
        r#"SELECT id AS "id!", organisation_id IS NOT NULL AS "organisation!: bool"
           FROM users WHERE email = ?"#,
        email
    )
    .fetch_optional(db)
    .await?
    .map(|r| (r.id, r.organisation))
    .ok_or_else(|| anyhow::anyhow!("aucun compte pour {email} : il doit s'être connecté une fois"))
}

/// Autorise un compte à un outil réservé. Vrai s'il ne l'était pas déjà.
/// Jamais un compte d'organisation (voir [`granted`]).
pub async fn grant(db: &SqlitePool, email: &str, id: &str) -> anyhow::Result<bool> {
    let tool = reserved(id)?;
    let (user, organisation) = account(db, email).await?;
    if organisation {
        anyhow::bail!(
            "{email} est un compte d'organisation (école) : les outils réservés ne s'y accordent pas"
        );
    }
    Ok(put_row(db, user, tool).await?)
}

/// Écrit la ligne de `tool_grants`. Vrai si elle n'existait pas.
async fn put_row(db: &SqlitePool, user: i64, tool: &str) -> Result<bool, sqlx::Error> {
    let now = crate::time::now();
    let done = sqlx::query!(
        "INSERT INTO tool_grants (user_id, tool, granted_at) VALUES (?, ?, ?)
         ON CONFLICT (user_id, tool) DO NOTHING",
        user,
        tool,
        now
    )
    .execute(db)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Efface la ligne de `tool_grants`. Vrai si elle existait.
async fn drop_row(db: &SqlitePool, user: i64, tool: &str) -> Result<bool, sqlx::Error> {
    let done = sqlx::query!(
        "DELETE FROM tool_grants WHERE user_id = ? AND tool = ?",
        user,
        tool
    )
    .execute(db)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Active ou coupe un outil `Tous` masquable pour tout le compte (Réglages ›
/// Modules) : la ligne n'existe que si l'état voulu n'est pas le défaut.
/// L'appelant a vérifié l'outil ; les outils réservés ne passent jamais ici :
/// leur ligne les accorde.
pub async fn set_enabled(
    db: &SqlitePool,
    user_id: i64,
    tool: &Tool,
    enabled: bool,
) -> AppResult<()> {
    debug_assert!(tool.acces == Acces::Tous && tool.maskable);
    // Compte d'école : Tableaux est allumé d'office, donc « coupé » se retient par une ligne à part.
    if tool.id == "tableaux"
        && crate::organisations::du_compte(db, user_id)
            .await?
            .is_some()
    {
        let (met, retire) = if enabled {
            ("tableaux", TABLEAUX_COUPE)
        } else {
            (TABLEAUX_COUPE, "tableaux")
        };
        put_row(db, user_id, met).await?;
        drop_row(db, user_id, retire).await?;
        return Ok(());
    }
    if enabled == tool.actif_par_defaut {
        drop_row(db, user_id, tool.id).await?;
    } else {
        put_row(db, user_id, tool.id).await?;
    }
    Ok(())
}

/// Le compte s'accorde ou se retire lui-même un outil réservé que le serveur
/// ouvre à tous (la mémoire avec `MEMOIRE_TOKEN_SERVICE`). L'appelant a
/// vérifié l'outil.
pub async fn set_grant(db: &SqlitePool, user_id: i64, tool: &Tool, enabled: bool) -> AppResult<()> {
    debug_assert!(tool.acces == Acces::Autorises);
    if enabled {
        put_row(db, user_id, tool.id).await?;
    } else {
        drop_row(db, user_id, tool.id).await?;
    }
    Ok(())
}

/// Retire l'autorisation. Vrai si le compte l'avait. Ses réglages par espace
/// restent, pour une autorisation future.
pub async fn revoke(db: &SqlitePool, email: &str, id: &str) -> anyhow::Result<bool> {
    let tool = reserved(id)?;
    let (user, _) = account(db, email).await?;
    Ok(drop_row(db, user, tool).await?)
}

/// Les outils réservés, chacun avec les adresses des comptes autorisés.
pub async fn grants(db: &SqlitePool) -> anyhow::Result<Vec<(&'static Tool, Vec<String>)>> {
    let mut list = Vec::new();
    for tool in TOOLS.iter().filter(|t| t.acces == Acces::Autorises) {
        let emails = sqlx::query_scalar!(
            "SELECT u.email FROM tool_grants g JOIN users u ON u.id = g.user_id
             WHERE g.tool = ? ORDER BY u.email",
            tool.id
        )
        .fetch_all(db)
        .await?;
        list.push((tool, emails));
    }
    Ok(list)
}

/// Affiche ou masque un outil dans un espace, pour ce compte. L'espace doit
/// être accessible au compte (vérifié par l'appelant) ; l'outil doit être
/// réglable (`Shown::tool`, vérifié par l'appelant).
pub async fn store(
    db: &SqlitePool,
    user_id: i64,
    space_id: i64,
    tool: &Tool,
    shown: bool,
) -> AppResult<()> {
    if !tool.maskable {
        return Ok(());
    }
    sqlx::query!(
        "INSERT INTO space_tools (user_id, space_id, tool, shown) VALUES (?, ?, ?, ?)
         ON CONFLICT (user_id, space_id, tool) DO UPDATE SET shown = excluded.shown",
        user_id,
        space_id,
        tool.id,
        shown
    )
    .execute(db)
    .await?;
    Ok(())
}

/// La liste contient cet outil (pour les gabarits, qui n'ont pas de closures).
pub fn contains(tools: &[&Tool], id: &str) -> bool {
    tools.iter().any(|t| t.id == id)
}

/// Les lignes du menu : Notes et Convertir n'en ont pas, ils sont dans
/// Fichiers. Ils la gardent là où Fichiers est masqué
/// ([`Shown::notes_seules`]). Le Journal et Candidatures n'en ont qu'une,
/// « Alternance », celle du premier affiché.
pub fn lignes<'a>(tools: &'a [&'static Tool]) -> impl Iterator<Item = &'static Tool> + 'a {
    tools.iter().copied().filter(|t| match t.id {
        "notes" | "tools" => !contains(tools, "files"),
        "candidatures" => !contains(tools, "journal"),
        _ => true,
    })
}

/// L'entrée de menu mise en avant (`Shell::nav`) est cet outil, ou la ligne
/// qui le porte (voir [`lignes`]).
pub fn is_current(nav: &str, tool: &Tool) -> bool {
    nav == tool.id
        || (nav == "tools" && tool.id == "files")
        || (ALTERNANCE.contains(&nav) && onglet_alternance(tool))
}

/// Adresses dont la page prend l'espace en préfixe (voir `spaces::url`).
pub fn is_scoped_route(path: &str) -> bool {
    TOOLS.iter().any(|t| t.scoped && t.route == path)
}

/// Raccourci du téléphone qui dépend d'un outil (« Note rapide » suit
/// Notes) ; `None` s'il ne dépend d'aucun.
pub fn tool_of_tab(key: &str) -> Option<&'static str> {
    match key {
        "new-note" => Some("notes"),
        key => get(key).map(|t| t.id),
    }
}

/// Réponse à l'adresse d'un outil masqué : retour à l'accueil de l'espace,
/// avec un message et un lien vers les réglages. `None` si l'outil est
/// affiché.
pub async fn guard(ctx: &crate::auth::session::Ctx, id: &str) -> AppResult<Option<Response>> {
    // Module coupé par le compte (Réglages › Outils) : la page n'existe pas.
    if ctx.tools.tool(id).is_none() {
        return Err(crate::web::AppError::NotFound);
    }
    if ctx.tools.is_shown(id) {
        return Ok(None);
    }
    ctx.flash_link("error", HIDDEN, "/settings/espaces", "Ouvrir les réglages")
        .await?;
    // `spaces::url::rewrite` remet l'espace de la requête devant « / ».
    Ok(Some(crate::web::see_other("/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registre_coherent() {
        for (i, tool) in TOOLS.iter().enumerate() {
            assert!(
                TOOLS[..i].iter().all(|t| t.id != tool.id),
                "identifiant en double : {}",
                tool.id
            );
            assert!(
                TOOLS[..i].iter().all(|t| t.command != tool.command),
                "mot de commande en double : {}",
                tool.command
            );
            assert!(tool.route.starts_with('/'));
            // L'accueil reste toujours ; un outil caché par défaut doit
            // pouvoir être affiché, donc être masquable.
            assert!(tool.maskable || tool.default_shown);
        }
        assert!(!get("dashboard").unwrap().maskable);
    }

    #[test]
    fn avant_premiere_et_memoire_seulement_pour_ultra() {
        use crate::abonnement::Niveau::*;
        let nouveau = Tool {
            id: "nouveau",
            avant_premiere: true,
            ..*get("1life").unwrap()
        };
        let tools = [
            nouveau,
            Tool {
                ..*get("memoire").unwrap()
            },
            Tool {
                ..*get("1life").unwrap()
            },
        ];
        assert!(par_niveau(&tools, Basic).is_empty());
        assert!(par_niveau(&tools, Premium).is_empty());
        // 1Life n'est jamais vendu.
        assert_eq!(par_niveau(&tools, Ultra), ["nouveau", "memoire"]);
        // Aujourd'hui, aucun module du registre n'est en avant-première.
        assert_eq!(par_niveau(TOOLS, Ultra), ["memoire"]);
    }

    #[test]
    fn table_de_verite_de_la_coupure() {
        let mut actif = Tool {
            ..*get("notes").unwrap()
        };
        // Actif par défaut : sans ligne actif, avec ligne coupé.
        assert!(!is_cut(&actif, false) && is_cut(&actif, true));
        // Éteint par défaut : sans ligne coupé, avec ligne actif.
        actif.actif_par_defaut = false;
        assert!(is_cut(&actif, false) && !is_cut(&actif, true));
        // L'accueil ne se coupe jamais ; un outil réservé n'est pas concerné.
        assert!(!is_cut(get("dashboard").unwrap(), true));
        assert!(!is_cut(get("1life").unwrap(), true) && !is_cut(get("1life").unwrap(), false));
        // Sans ligne, seuls les modules éteints par défaut sont coupés ; les
        // huit outils d'origine, eux, restent affichés (rien ne change pour
        // les comptes existants).
        let sans_ligne = cut_of(&[]);
        assert!(sans_ligne.contains(&"journal") && !sans_ligne.contains(&"notes"));
        for t in TOOLS
            .iter()
            .filter(|t| t.acces == Acces::Tous && t.maskable)
        {
            assert_eq!(sans_ligne.contains(&t.id), !t.actif_par_defaut, "{}", t.id);
        }
        // Une ligne inverse : elle coupe Notes, elle allume le Journal.
        let lignes: Vec<String> = ["notes", "journal"].map(String::from).into();
        let coupes = cut_of(&lignes);
        assert!(coupes.contains(&"notes") && !coupes.contains(&"journal"));
    }

    #[test]
    fn valeurs_par_defaut_et_reglages() {
        let shown = Shown::from_rows(&[], &[]);
        assert!(
            TOOLS
                .iter()
                .filter(|t| t.acces == Acces::Tous && t.actif_par_defaut)
                .all(|t| shown.is_shown(t.id) == t.default_shown)
        );

        let rows = vec![
            ("files".to_string(), false),
            ("dashboard".to_string(), false),
            ("inconnu".to_string(), true),
        ];
        let shown = Shown::from_rows(&rows, &[]);
        assert!(!shown.is_shown("files"));
        assert!(shown.is_shown("notes") && shown.notes_seules());
        // L'accueil ne se masque pas, même avec une ligne en base.
        assert!(shown.is_shown("dashboard"));
        assert!(!shown.is_shown("inconnu") && shown.tool("inconnu").is_none());
        // Un outil `Tous` coupé par le compte disparaît ; l'accueil ne se coupe pas.
        let off = vec!["notes".to_string(), "dashboard".to_string()];
        let shown = Shown::from_rows(&[], &off);
        assert!(shown.tool("notes").is_none() && !shown.is_shown("notes"));
        assert!(shown.is_shown("dashboard") && shown.is_shown("tasks"));
        assert!(!shown.notes_seules());
        let ids = |tools: &[&'static Tool]| lignes(tools).map(|t| t.id).collect::<Vec<_>>();
        let tous: Vec<_> = ["notes", "files"].iter().filter_map(|id| get(id)).collect();
        assert_eq!(ids(&tous), ["files"]);
        assert_eq!(ids(&tous[..1]), ["notes"]);
        // Convertir : masqué, il s'ouvre quand même tant que Fichiers est là.
        let masque =
            |ids: &[&str]| -> Vec<_> { ids.iter().map(|i| (i.to_string(), false)).collect() };
        assert!(Shown::from_rows(&masque(&["tools"]), &[]).is_shown("tools"));
        assert!(!Shown::from_rows(&masque(&["tools", "files"]), &[]).is_shown("tools"));
        let menu = |rows: &[(String, bool)], granted: &[&str]| {
            let granted: Vec<String> = granted.iter().map(|g| g.to_string()).collect();
            ids(&Shown::from_rows(rows, &granted)
                .visible()
                .collect::<Vec<_>>())
        };
        assert!(!menu(&[], &[]).contains(&"tools"));
        assert!(menu(&masque(&["files"]), &[]).contains(&"tools"));
        assert_eq!(at("/files?q=x").map(|t| t.id), Some("files"));
        assert_eq!(tool_of_tab("new-note"), Some("notes"));
        assert_eq!(tool_of_tab("search"), None);
    }

    /// Une ligne « Alternance » pour le Journal, Candidatures ou les deux ; un
    /// onglet coupé ou masqué n'est pas rouvert par l'autre.
    #[test]
    fn alternance_reunit_le_journal_et_candidatures() {
        let vu = |allumes: &[&str], masques: &[&str]| {
            let granted: Vec<String> = allumes.iter().map(|g| g.to_string()).collect();
            let rows: Vec<_> = masques.iter().map(|m| (m.to_string(), false)).collect();
            let shown = Shown::from_rows(&rows, &granted);
            let visibles: Vec<_> = shown.visible().collect();
            let menu: Vec<_> = lignes(&visibles)
                .filter(|t| t.nom_long() == "Alternance")
                .map(|t| t.route)
                .collect();
            (menu, ALTERNANCE.map(|id| shown.is_shown(id)))
        };
        assert_eq!(vu(&[], &[]), (vec![], [false, false]));
        assert_eq!(vu(&["journal"], &[]), (vec!["/journal"], [true, false]));
        assert_eq!(
            vu(&["candidatures"], &[]),
            (vec!["/candidatures"], [false, true])
        );
        assert_eq!(
            vu(&["journal", "candidatures"], &[]),
            (vec!["/journal"], [true, true])
        );
        assert_eq!(
            vu(&["journal", "candidatures"], &["journal"]),
            (vec!["/candidatures"], [false, true])
        );
        let journal = get("journal").unwrap();
        assert!(is_current("candidatures", journal) && is_current("journal", journal));
        assert!(is_current("tools", get("files").unwrap()));
        assert!(!is_current("files", journal) && !is_current("journal", get("files").unwrap()));
    }
}
