//! La liste des commandes, pour la page ouverte.
//!
//! C'est la seule définition des commandes : le navigateur la reçoit pour
//! compléter la saisie, et `POST /cmd` la relit pour exécuter une ligne.
//! Ce qui dépend de la page (une note ou un fichier ouvert) et du compte
//! (ses espaces, ses tâches du jour, ses tags) y est déjà résolu.

use super::{Action, Arg, Choice, Mode, Node, Vars, day_choices, space_choices, template_choices};
use crate::AppState;
use crate::auth::session::Ctx;
use crate::tools::{self, Conversion};
use crate::web::AppResult;
use crate::{dashboard, notes};

/// L'élément ouvert dans la page, s'il y en a un.
pub enum Opened {
    Nothing,
    Note {
        id: i64,
        space_id: i64,
        title: String,
        pinned: bool,
    },
    File {
        id: i64,
        space_id: i64,
        name: String,
        mime: String,
        /// Fichier de l'onglet Outils, pas encore rangé dans un espace.
        temporary: bool,
    },
}

/// Identifiant de `/files/12` ou `/notes/3`, selon le préfixe.
fn item_id(page: &str, prefix: &str) -> Option<i64> {
    page.split(['?', '#'])
        .next()?
        .strip_prefix(prefix)?
        .parse()
        .ok()
}

/// Ce qu'affiche la page (adresse sans l'espace) : une note, un fichier de
/// l'utilisateur, ou rien de tel.
pub async fn opened(ctx: &Ctx, state: &AppState, page: &str) -> AppResult<Opened> {
    if let Some(id) = item_id(page, "/files/").filter(|_| !ctx.tools.is_cut("files")) {
        if let Some(file) = crate::files::voir(&state.db, ctx.user.id, id).await? {
            return Ok(Opened::File {
                id,
                space_id: file.space_id,
                name: file.name,
                mime: file.mime,
                temporary: file.expires_at.is_some(),
            });
        }
    } else if let Some(id) = item_id(page, "/notes/").filter(|_| !ctx.tools.is_cut("notes")) {
        let note = sqlx::query!(
            r#"SELECT space_id, title, pinned AS "pinned!: bool" FROM notes WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)"#,
            id,
            ctx.user.id
        )
        .fetch_optional(&state.db)
        .await?;
        if let Some(note) = note {
            return Ok(Opened::Note {
                id,
                space_id: note.space_id,
                title: crate::notes::nom_de(
                    &state.db,
                    id,
                    crate::notes::cle::cle().titre(id, &note.title)?,
                )
                .await?,
                pinned: note.pinned,
            });
        }
    }
    Ok(Opened::Nothing)
}

const ON_ITEM: &str = "S'emploie sur une note ou un fichier ouvert.";
const ON_NOTE: &str = "S'emploie sur une note ouverte.";
const ON_FILE: &str = "S'emploie sur un fichier ouvert.";
const NOT_KEPT: &str =
    "Ce fichier n'est pas encore rangé : garde-le d'abord dans un espace (/garder).";
const NO_CONVERSION: &str =
    "Ce fichier ne se convertit pas, ou les conversions ne sont pas activées.";
const CONFIRM: &str = "Entrée encore pour confirmer.";

/// Toutes les commandes, dans l'ordre où la barre les propose.
pub async fn tree(ctx: &Ctx, state: &AppState, opened: &Opened) -> AppResult<Vec<Node>> {
    let spaces = |prefix: &str| space_choices(&ctx.spaces, |_| true, prefix);
    // #date et #cours, proposés dans les textes libres (titres, tags…).
    let vars = Vars::now(ctx, state).await?.choices();
    let with_vars = |mut values: Vec<Choice>| {
        values.extend(vars.iter().cloned());
        values
    };

    let agenda_words = {
        let mut words = vec![
            Choice::new("jour", "Vue d'un jour"),
            Choice::new("semaine", "Vue de la semaine"),
        ];
        words.extend(day_choices(""));
        words
    };
    let task_options = {
        let mut options = spaces("@");
        options.extend(day_choices("+"));
        with_vars(options)
    };

    let note_options = {
        let mut options = spaces("@");
        let templates = notes::modeles::list(&state.db, ctx.user.id).await?;
        options.extend(template_choices(&templates));
        options
    };

    let add_task = Node::new("tâche", "Ajouter une tâche", Action::AddTask)
        .aliases(&["task"])
        .arg(
            Arg::new(
                Mode::Free,
                "<titre> [@espace] [+quand : +demain, +lundi]",
                true,
            )
            .values(task_options),
        );

    let mut tree = vec![
        Node::new("aide", "Toutes les commandes", Action::Help).aliases(&["help"]),
        Node::group(
            "aller",
            "Aller à une page",
            // Les outils affichés dans l'espace, tirés du registre
            // (src/registry.rs) : un outil masqué n'est ni proposé ni compris.
            ctx.tools
                .visible()
                .map(|tool| {
                    let node = if tool.id == "calendar" {
                        // L'agenda prend un jour : `/aller agenda demain`.
                        Node::new(tool.command, tool.name, Action::GoAgenda).arg(
                            Arg::new(
                                Mode::Free,
                                "[jour|semaine] [quand : demain, lundi, 14/11]",
                                false,
                            )
                            .values(agenda_words.clone()),
                        )
                    } else {
                        let page = match tool.id {
                            "notes" => notes::LISTE,
                            _ => tool.route,
                        };
                        Node::new(tool.command, tool.name, Action::GoPage(page))
                    };
                    node.aliases(tool.aliases)
                })
                .chain([
                    Node::new("réglages", "Réglages", Action::GoPage("/settings"))
                        .aliases(&["settings", "parametres"]),
                    Node::new("guide", "Guide de style", Action::GoPage("/styleguide"))
                        .aliases(&["styleguide"]),
                ])
                .collect(),
        )
        .aliases(&["go"]),
        Node::new("ouvrir", "Ouvrir une note ou un fichier", Action::Open)
            .aliases(&["open"])
            .arg(Arg::new(Mode::Remote, "<titre ou mot du texte>", true)),
        Node::new(
            "chercher",
            "Chercher dans les notes et les fichiers de l'espace",
            Action::Search,
        )
        .aliases(&["search"])
        .arg(Arg::new(Mode::Free, "<texte>", true).values(with_vars(Vec::new()))),
        Node::new("espace", "Changer d'espace", Action::Space)
            .aliases(&["space"])
            .arg(
                Arg::new(Mode::Choice, "<espace>", true).values(space_choices(
                    &ctx.spaces,
                    |s| s.id != ctx.active.id,
                    "",
                )),
            ),
        Node::group(
            "ajouter",
            "Créer une tâche, une note, un espace, envoyer un fichier",
            vec![
                add_task.clone(),
                Node::new("note", "Créer une note", Action::AddNote).arg(
                    Arg::new(Mode::Free, "[titre] [@espace] [%modèle]", false)
                        .values(with_vars(note_options)),
                ),
                {
                    let file = Node::new("fichier", "Envoyer un fichier", Action::AddFile)
                        .aliases(&["file"]);
                    if state.config.files.is_some() {
                        file
                    } else {
                        file.off("Les fichiers ne sont pas activés sur ce serveur.")
                    }
                },
                Node::new("espace", "Créer un espace", Action::AddSpace)
                    .aliases(&["space"])
                    .arg(Arg::new(Mode::Free, "<nom>", true).values(with_vars(Vec::new()))),
                Node::new("agenda", "Ajouter un agenda (flux iCal)", Action::AddAgenda)
                    .aliases(&["calendar"])
                    .arg(
                        Arg::new(Mode::Free, "<url https://…> [@espace] [nom]", true)
                            .values(spaces("@")),
                    ),
            ],
        )
        .aliases(&["add"]),
        // La plus tapée se passe aussi de « ajouter » : `/tâche Rendre le livre`.
        add_task,
    ];

    // Les tâches du jour : à cocher, à décocher, à supprimer.
    let tasks = if ctx.tools.is_cut("tasks") {
        Vec::new()
    } else {
        dashboard::day_tasks(&state.db, ctx, dashboard::command_rule(ctx)).await?
    };
    let task_choices = |done: Option<bool>| -> Vec<Choice> {
        tasks
            .iter()
            .filter(|t| done.is_none_or(|d| t.done == d))
            .map(|t| {
                let help = ctx.tag_of(t.space_id).map(|s| s.name).unwrap_or_default();
                Choice::new(t.title.clone(), help)
            })
            .collect()
    };
    let with_tasks = |node: Node, choices: Vec<Choice>, none: &'static str| {
        if choices.is_empty() {
            node.off(none)
        } else {
            node.arg(Arg::new(Mode::Line, "<tâche>", true).values(choices))
        }
    };
    tree.push(with_tasks(
        Node::new("fait", "Cocher une tâche du jour", Action::Done).aliases(&["done"]),
        task_choices(Some(false)),
        "Aucune tâche à cocher aujourd'hui.",
    ));
    tree.push(with_tasks(
        Node::new(
            "décocher",
            "Décocher une tâche cochée aujourd'hui",
            Action::Undone,
        )
        .aliases(&["undone"]),
        task_choices(Some(true)),
        "Aucune tâche cochée aujourd'hui.",
    ));

    // Supprimer : la note ou le fichier ouvert, ou une tâche du jour.
    let delete_task = with_tasks(
        Node::new("tâche", "Supprimer une tâche du jour", Action::DeleteTask)
            .aliases(&["task"])
            .confirm(format!("Supprimer cette tâche ? {CONFIRM}")),
        task_choices(None),
        "Aucune tâche du jour.",
    );
    let delete = |help: &str| Node {
        children: vec![delete_task.clone()],
        ..Node::new("supprimer", help, Action::Delete).aliases(&["delete"])
    };
    tree.push(match opened {
        Opened::Note { title, .. } => delete("Supprimer cette note, ou une tâche (/supprimer tâche)")
            .runnable()
            .confirm(format!("Supprimer la note « {} » ? {CONFIRM}", title)),
        Opened::File { name, .. } => delete("Supprimer ce fichier, ou une tâche (/supprimer tâche)")
            .runnable()
            .confirm(format!("Supprimer le fichier « {name} » ? {CONFIRM}")),
        Opened::Nothing if delete_task.off.is_none() => delete("Supprimer une tâche du jour"),
        Opened::Nothing => delete("Supprimer").off(
            "S'emploie sur une note ou un fichier ouvert, ou pour une tâche du jour (/supprimer tâche).",
        ),
    });

    // Sur la page d'une note ou d'un fichier : le déplacer.
    let item_space = match opened {
        Opened::Note { space_id, .. } => Some(*space_id),
        Opened::File {
            space_id,
            temporary: false,
            ..
        } => Some(*space_id),
        _ => None,
    };
    let move_to =
        Node::new("déplacer", "Déplacer vers un autre espace", Action::Move).aliases(&["move"]);
    tree.push(match (item_space, opened) {
        (Some(space_id), _) => move_to.arg(
            Arg::new(Mode::Choice, "<espace>", true).values(space_choices(
                &ctx.spaces,
                |s| s.id != space_id,
                "",
            )),
        ),
        (None, Opened::File { .. }) => move_to.off(NOT_KEPT),
        (None, _) => move_to.off(ON_ITEM),
    });

    // Sur la page d'un fichier : ses conversions, comme son menu « Convertir ».
    let conversions = match opened {
        Opened::File { mime, .. } if state.config.work_dir.is_some() => {
            tools::conversions_for(mime)
        }
        _ => Vec::new(),
    };
    let is_file = matches!(opened, Opened::File { .. });
    let convert =
        Node::new("convertir", "Convertir ce fichier", Action::Group).aliases(&["convert"]);
    let outputs: Vec<Node> = conversions
        .iter()
        .filter(|c| **c != Conversion::Compress)
        .map(|c| {
            let node = Node::new(c.key(), c.label(), Action::Convert(*c));
            match c {
                Conversion::Jpg => node.aliases(&["jpeg"]),
                Conversion::Pages => node.arg(Arg::new(Mode::Free, "<pages : 2-4 ou 3>", true)),
                _ => node,
            }
        })
        .collect();
    tree.push(match (is_file, outputs.is_empty()) {
        (true, false) => Node {
            children: outputs,
            ..convert
        },
        (true, true) => convert.off(NO_CONVERSION),
        (false, _) => convert.off(ON_FILE),
    });
    let compress = Node::new(
        "compresser",
        "Compresser ce fichier (une copie plus légère)",
        Action::Compress,
    )
    .aliases(&["compress"]);
    tree.push(
        match (is_file, conversions.contains(&Conversion::Compress)) {
            (true, true) => compress,
            (true, false) => compress.off(NO_CONVERSION),
            (false, _) => compress.off(ON_FILE),
        },
    );

    // Sur la page d'une note : tags et épinglage.
    let tag = Node::new(
        "étiquette",
        "Ajouter une étiquette à cette note",
        Action::Tag,
    )
    .aliases(&["tag"]);
    let untag = Node::new(
        "sans-étiquette",
        "Retirer une étiquette de cette note",
        Action::Untag,
    )
    .aliases(&["untag"]);
    let pin = |help: &str| Node::new("épingler", help, Action::Pin).aliases(&["pin"]);
    match opened {
        Opened::Note { id, pinned, .. } => {
            let mine: Vec<String> = notes::tags_of(&state.db, ctx.user.id, *id)
                .await?
                .into_iter()
                .map(|t| t.name)
                .collect();
            let others: Vec<Choice> = notes::all_tag_names(&state.db, ctx.user.id)
                .await?
                .into_iter()
                .filter(|name| !mine.contains(name))
                .map(|name| Choice::new(name, ""))
                .collect();
            tree.push(tag.arg(Arg::new(Mode::Free, "<étiquette>", true).values(with_vars(others))));
            tree.push(if mine.is_empty() {
                untag.off("Cette note n'a pas d'étiquette.")
            } else {
                untag.arg(
                    Arg::new(Mode::Line, "<étiquette>", true)
                        .values(mine.into_iter().map(|name| Choice::new(name, "")).collect()),
                )
            });
            tree.push(pin(if *pinned {
                "Désépingler cette note"
            } else {
                "Épingler cette note"
            }));
        }
        _ => {
            tree.push(tag.off(ON_NOTE));
            tree.push(untag.off(ON_NOTE));
            tree.push(pin("Épingler une note").off(ON_NOTE));
        }
    }

    // Sur la page d'un fichier : le garder (onglet Outils), le télécharger.
    let keep =
        Node::new("garder", "Garder ce fichier dans un espace", Action::Keep).aliases(&["keep"]);
    tree.push(match opened {
        Opened::File {
            temporary: true, ..
        } => keep.arg(Arg::new(Mode::Choice, "<espace>", true).values(spaces(""))),
        Opened::File { .. } => keep.off("Ce fichier est déjà rangé dans un espace."),
        _ => keep.off("S'emploie sur un fichier déposé dans Convertir, pas encore rangé."),
    });
    let download =
        Node::new("télécharger", "Télécharger ce fichier", Action::Download).aliases(&["download"]);
    tree.push(if is_file {
        download
    } else {
        download.off(ON_FILE)
    });

    // Module Portfolio : seulement pour l'administrateur, pilote réglé.
    if crate::portfolio::for_user(state, ctx.user.id)
        .await?
        .is_some()
    {
        tree.push(Node::group(
            "portfolio",
            "Portfolio (remim.me) : synthèse, republier, revenir en arrière",
            vec![
                Node::new(
                    "synthèse",
                    "Écrire une synthèse de veille",
                    Action::GoPage(crate::portfolio::PAGE),
                )
                .aliases(&["syntheses", "ecrire"]),
                Node::new("republier", "Republier le site", Action::PortfolioRepublish)
                    .aliases(&["publier"])
                    .confirm(format!("Republier remim.me (quelques minutes) ? {CONFIRM}")),
                Node::new(
                    "retour",
                    "Revenir à la version précédente du site",
                    Action::PortfolioRollback,
                )
                .aliases(&["retour-arriere", "rollback"])
                .confirm(format!(
                    "Remettre en ligne la version précédente de remim.me ? {CONFIRM}"
                )),
            ],
        ));
    }

    // Réglages et compte.
    tree.extend([
        Node::group(
            "thème",
            "Changer de thème",
            vec![
                Node::new("sombre", "Thème sombre", Action::Theme("dark")).aliases(&["dark"]),
                Node::new("clair", "Thème clair", Action::Theme("light")).aliases(&["light"]),
                Node::new("système", "Suivre le système", Action::Theme("system"))
                    .aliases(&["system", "auto"]),
            ],
        ),
        Node::group(
            "taille",
            "Taille de l'interface",
            vec![
                Node::new("normal", "Taille normale", Action::Size("small"))
                    .aliases(&["petit", "small"]),
                Node::new("grand", "Interface plus grande", Action::Size("normal")),
                Node::new(
                    "très-grand",
                    "Interface encore plus grande",
                    Action::Size("large"),
                )
                .aliases(&["large"]),
            ],
        )
        .aliases(&["size"]),
        Node::new(
            "barre",
            if ctx.user.sidebar_floating {
                "Ancrer la barre latérale"
            } else {
                "Détacher la barre latérale (cachée à gauche)"
            },
            Action::Sidebar,
        )
        .aliases(&["sidebar"]),
        Node::new("rafraîchir", "Relire l'agenda", Action::Refresh).aliases(&["refresh"]),
        Node::new("déconnexion", "Se déconnecter", Action::Logout).aliases(&["logout"]),
    ]);

    Ok(tree
        .into_iter()
        .filter_map(|node| without_cut(node, ctx, ""))
        .collect())
}

/// Le module dont dépend une commande (mots tapés, séparés par un espace).
fn module_of(path: &str) -> Option<&'static str> {
    Some(match path {
        "chercher" | "étiquette" | "sans-étiquette" | "épingler" | "ajouter note" => "notes",
        "fait" | "décocher" | "tâche" | "ajouter tâche" | "supprimer tâche" => "tasks",
        "garder" | "télécharger" | "convertir" | "compresser" | "ajouter fichier" => "files",
        "rafraîchir" | "ajouter agenda" => "calendar",
        _ => return None,
    })
}

/// La commande et ses sous-commandes, sans celles d'un module que le compte a
/// coupé (Réglages › Modules) ; un groupe vidé disparaît aussi.
fn without_cut(mut node: Node, ctx: &Ctx, parent: &str) -> Option<Node> {
    let path = format!("{parent}{}", node.name);
    // `/ouvrir` cherche dans les notes et les fichiers : il ne reste rien à
    // ouvrir si les deux sont coupés.
    let nothing_to_open =
        path == "ouvrir" && ctx.tools.is_cut("notes") && ctx.tools.is_cut("files");
    if nothing_to_open || module_of(&path).is_some_and(|m| ctx.tools.is_cut(m)) {
        return None;
    }
    let had_children = !node.children.is_empty();
    let prefix = format!("{path} ");
    node.children = node
        .children
        .into_iter()
        .filter_map(|child| without_cut(child, ctx, &prefix))
        .collect();
    (!had_children || !node.children.is_empty() || node.run).then_some(node)
}
