import Foundation

/// Les onglets de la barre du bas. « Plus » est toujours le dernier.
enum Onglet: String, CaseIterable, Identifiable, Sendable {
    case accueil, taches, notes, fichiers, agenda, messages, revisions, minuteur, tableaux, plus

    var id: String { rawValue }

    var titre: String {
        switch self {
        case .accueil: "Accueil"
        case .taches: "Tâches"
        case .notes: "Notes"
        case .fichiers: "Fichiers"
        case .agenda: "Agenda"
        case .messages: "Messages"
        case .revisions: "Révisions"
        case .minuteur: "Minuteur"
        case .tableaux: "Tableaux"
        case .plus: "Plus"
        }
    }

    var symbole: String {
        switch self {
        case .accueil: "house"
        case .taches: "checklist"
        case .notes: "text.book.closed"
        case .fichiers: "folder"
        case .agenda: "calendar"
        case .messages: "bubble.left"
        case .revisions: "graduationcap"
        case .minuteur: "timer"
        case .tableaux: "pencil.and.scribble"
        case .plus: "ellipsis"
        }
    }

    /// Une clé de `mobile_tabs` (`src/tabbar.rs`). Les actions (`new-note`,
    /// `search`, `settings`…) ne sont pas des onglets : l'app les range dans « Plus ».
    init?(cle: String) {
        switch cle {
        case "dashboard": self = .accueil
        case "tasks": self = .taches
        case "notes": self = .notes
        case "files": self = .fichiers
        case "calendar": self = .agenda
        case "messages": self = .messages
        case "revisions": self = .revisions
        case "minuteur": self = .minuteur
        case "tableaux": self = .tableaux
        default: return nil
        }
    }
}

/// La liste des onglets et celui qui est choisi, dans une seule valeur : on ne
/// change jamais l'un sans l'autre. Le SDK 27 peut planter si la sélection d'un
/// `TabView` vise un onglet absent ; ici la sélection est corrigée dans la même
/// mutation que la liste.
struct Barre: Equatable, Sendable {
    /// 4 onglets au plus, puis « Plus » (le système n'en ajoute pas un second à 5).
    static let maximum = 4
    static let parDefaut = ["dashboard", "tasks", "notes", "calendar"]

    private(set) var onglets: [Onglet]
    var selection: Onglet

    init(cles: [String] = Barre.parDefaut, selection: Onglet? = nil) {
        let liste = Barre.onglets(pour: cles)
        onglets = liste
        self.selection = selection.flatMap { liste.contains($0) ? $0 : nil } ?? liste[0]
    }

    /// Nouvelle liste (réglage changé, module coupé) : la sélection suit.
    mutating func remplacer(cles: [String]) {
        let liste = Barre.onglets(pour: cles)
        if !liste.contains(selection) { selection = liste[0] }
        onglets = liste
    }

    private static func onglets(pour cles: [String]) -> [Onglet] {
        var vus = Set<Onglet>()
        var liste = cles.compactMap(Onglet.init(cle:)).filter { vus.insert($0).inserted }
        liste = Array(liste.prefix(maximum))
        if liste.isEmpty { liste = parDefaut.compactMap(Onglet.init(cle:)) }
        return liste + [.plus]
    }
}
