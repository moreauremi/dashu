//! Barre de raccourcis du téléphone : en bas de l'écran, quatre entrées au
//! plus (trois sur le site avec la messagerie, qui ajoute Messages), choisies parmi les pages et actions de l'application (Réglages).
//!
//! Le choix est enregistré sur le compte (`users.mobile_tabs`), comme le
//! thème : il suit l'utilisateur d'un téléphone à l'autre.

/// Une entrée possible de la barre.
#[derive(Debug, PartialEq, Eq)]
pub struct Tab {
    /// Identifiant enregistré en base et utilisé dans le formulaire.
    pub key: &'static str,
    pub label: &'static str,
    /// Icône du sprite (`static/icons.svg`).
    pub icon: &'static str,
    /// Adresse de la page ; vide pour une action (« Rechercher » ouvre la
    /// barre).
    pub href: &'static str,
}

/// Nombre maximal d'entrées dans la barre.
pub const MAX: usize = 4;

/// Toutes les entrées possibles, dans l'ordre où elles s'affichent.
pub const ALL: [Tab; 12] = [
    Tab {
        key: "dashboard",
        label: "Accueil",
        icon: "dashboard",
        href: "/",
    },
    Tab {
        key: "tasks",
        label: "Tâches",
        icon: "tasks",
        href: "/tasks",
    },
    Tab {
        key: "notes",
        label: "Notes",
        icon: "notes",
        href: "/notes",
    },
    Tab {
        key: "files",
        label: "Fichiers",
        icon: "files",
        href: "/files",
    },
    Tab {
        key: "calendar",
        label: "Agenda",
        icon: "calendar",
        // Le téléphone n'a pas de vue Semaine : l'onglet mène droit au Jour.
        href: "/calendar?view=day",
    },
    Tab {
        key: "new-note",
        label: "Note rapide",
        icon: "plus",
        href: "/notes/new",
    },
    // La clé « search » date de la palette Ctrl+K : elle reste, les choix
    // enregistrés sur les comptes s'en servent.
    Tab {
        key: "search",
        label: "Rechercher",
        icon: "search",
        href: "",
    },
    Tab {
        key: "settings",
        label: "Réglages",
        icon: "settings",
        href: "/settings",
    },
    // Modules que le compte allume (Réglages › Modules) : éteints, ni proposés
    // ni affichés.
    Tab {
        key: "revisions",
        label: "Révisions",
        icon: "school",
        href: "/revisions",
    },
    Tab {
        key: "minuteur",
        label: "Minuteur",
        icon: "clock",
        href: "/minuteur",
    },
    Tab {
        key: "tableaux",
        label: "Tableaux",
        icon: "whiteboard",
        href: "/tableaux",
    },
    // Seulement quand la messagerie est ouverte à ce compte (`Tab::permis`).
    Tab {
        key: "messages",
        label: "Messages",
        icon: "chat",
        href: "/messages",
    },
];

impl Tab {
    /// Ce raccourci existe-t-il pour un compte dont la messagerie est ouverte
    /// ou non ? Éteinte, son choix déjà enregistré ne se montre plus.
    pub fn permis(&self, messagerie: bool) -> bool {
        messagerie || self.key != "messages"
    }
}

/// Choix par défaut, tant que l'utilisateur n'a rien réglé.
const DEFAULT: [&str; MAX] = ["dashboard", "notes", "calendar", "tasks"];

/// Le raccourci mène à la page ouverte (gabarit `_tabbar.html`).
pub fn is_current(key: &str, nav: &str) -> bool {
    key == nav
}

/// « Plus » s'allume sur sa page, et sur celles qui n'ont pas leur raccourci : c'est par lui qu'on y va.
pub fn plus_is_current(tabs: &[&Tab], nav: &str) -> bool {
    !nav.is_empty() && !tabs.iter().any(|tab| is_current(tab.key, nav))
}

/// Entrées à afficher, d'après la valeur enregistrée (`None` : par défaut), dans
/// l'ordre enregistré. Les identifiants inconnus ou répétés sont ignorés ;
/// au-delà de quatre, on coupe.
pub fn selected(stored: Option<&str>) -> Vec<&'static Tab> {
    let keys: Vec<&str> = match stored {
        Some(text) => text.split(',').map(str::trim).collect(),
        None => DEFAULT.to_vec(),
    };
    let mut tabs: Vec<&'static Tab> = Vec::new();
    for tab in keys
        .iter()
        .filter_map(|key| ALL.iter().find(|t| t.key == *key))
    {
        if !tabs.contains(&tab) {
            tabs.push(tab);
        }
    }
    tabs.truncate(MAX);
    if tabs.is_empty() {
        selected(None)
    } else {
        tabs
    }
}

/// Raccourcis au choix sur le site quand la messagerie est ouverte : Messages prend la cinquième place,
/// avec « Plus ». L'API et l'app iPhone gardent [`MAX`].
pub const MAX_SITE: usize = 3;

/// La barre du site : Fichiers (`fichiers` : il est affiché) tient lieu de
/// Notes, une seule fois. La valeur enregistrée et l'API ([`selected`]) gardent
/// `notes` : l'app iPhone a toujours cet onglet. Messagerie ouverte (`messagerie`) : les trois
/// premiers choix, puis Messages, toujours là ; un « messages » enregistré ne compte pas dans les trois.
pub fn du_site(stored: Option<&str>, fichiers: bool, messagerie: bool) -> Vec<&'static Tab> {
    let mut tabs: Vec<&'static Tab> = Vec::new();
    for tab in selected(stored) {
        let key = match tab.key {
            "notes" if fichiers => "files",
            key => key,
        };
        if let Some(tab) = ALL.iter().find(|t| t.key == key)
            && !tabs.contains(&tab)
        {
            tabs.push(tab);
        }
    }
    if messagerie {
        tabs.retain(|tab| tab.key != "messages");
        tabs.truncate(MAX_SITE);
        tabs.extend(ALL.iter().find(|tab| tab.key == "messages"));
    }
    tabs
}

/// Valeur à enregistrer pour ces identifiants (dans cet ordre), ou un message
/// d'erreur. Un identifiant inconnu est ignoré.
pub fn encode(keys: &[&str]) -> Result<String, String> {
    let mut chosen: Vec<&str> = Vec::new();
    for tab in keys
        .iter()
        .filter_map(|key| ALL.iter().find(|t| t.key == *key))
    {
        if !chosen.contains(&tab.key) {
            chosen.push(tab.key);
        }
    }
    match chosen.len() {
        0 => Err("Choisis au moins un raccourci.".into()),
        n if n > MAX => Err(format!("{MAX} raccourcis au plus.")),
        _ => Ok(chosen.join(",")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(tabs: &[&Tab]) -> Vec<&'static str> {
        tabs.iter().map(|t| t.key).collect()
    }

    #[test]
    fn choix_par_defaut() {
        assert_eq!(
            keys(&selected(None)),
            ["dashboard", "notes", "calendar", "tasks"]
        );
    }

    #[test]
    fn ordre_enregistre_inconnus_ignores_et_quatre_au_plus() {
        assert_eq!(
            keys(&selected(Some("settings,calendar,inconnu,settings"))),
            ["settings", "calendar"]
        );
        assert_eq!(
            keys(&selected(Some("dashboard,notes,calendar,new-note,search"))),
            ["dashboard", "notes", "calendar", "new-note"]
        );
        // Valeur abîmée : on retombe sur le choix par défaut.
        assert_eq!(keys(&selected(Some(""))), keys(&selected(None)));
    }

    #[test]
    fn fichiers_tient_lieu_de_notes_sur_le_site() {
        assert_eq!(
            keys(&du_site(None, true, false)),
            ["dashboard", "files", "calendar", "tasks"]
        );
        assert_eq!(
            keys(&du_site(Some("files,search,notes"), true, false)),
            ["files", "search"]
        );
        // Là où Fichiers est masqué, Notes garde sa liste.
        assert_eq!(keys(&du_site(None, false, false)), keys(&selected(None)));
    }

    #[test]
    fn messages_est_toujours_la_avec_la_messagerie() {
        // Par défaut : Accueil, Fichiers, Agenda, Messages (Tâches passe dans Plus).
        assert_eq!(
            keys(&du_site(None, true, true)),
            ["dashboard", "files", "calendar", "messages"]
        );
        // Quatre choix : les trois premiers restent, le quatrième est dans Plus.
        assert_eq!(
            keys(&du_site(
                Some("settings,calendar,search,dashboard"),
                true,
                true
            )),
            ["settings", "calendar", "search", "messages"]
        );
        // Un « messages » enregistré ne se montre pas deux fois et ne prend pas une des trois places.
        assert_eq!(
            keys(&du_site(
                Some("messages,dashboard,calendar,search"),
                true,
                true
            )),
            ["dashboard", "calendar", "search", "messages"]
        );
        // Sans messagerie, rien ne change.
        assert_eq!(
            keys(&du_site(
                Some("dashboard,calendar,search,tasks"),
                true,
                false
            )),
            ["dashboard", "calendar", "search", "tasks"]
        );
    }

    #[test]
    fn encodage_valide() {
        assert_eq!(
            encode(&["search", "dashboard", "search"]).as_deref(),
            Ok("search,dashboard")
        );
        assert_eq!(
            encode(&["messages", "notes"]).as_deref(),
            Ok("messages,notes"),
        );
        assert!(encode(&[]).is_err());
        assert!(encode(&["dashboard", "notes", "calendar", "search", "settings"]).is_err());
        assert!(encode(&["inconnu"]).is_err());
    }
}
