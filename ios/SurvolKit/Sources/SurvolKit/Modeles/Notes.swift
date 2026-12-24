// Notes : `GET /notes` (NoteSummary), `GET /notes/{id}` (NoteOut), `POST` et `PATCH`.

import Foundation

public struct ResumeNote: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var title: String
    public var space: String
    public var pinned: Bool
    public var tags: [String]
    /// Début du texte sans Markdown, ou passage trouvé par la recherche.
    public var excerpt: String
    public var updated_at: Horodatage
}

extension ResumeNote {
    /// Une note qu'on vient de créer, avant que la liste la rende.
    public init(_ note: Note) {
        self.init(id: note.id, title: note.title, space: note.space, pinned: note.pinned, tags: note.tags, excerpt: "", updated_at: note.updated_at)
    }
}

public struct Note: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var title: String
    public var body_md: String
    public var space: String
    public var pinned: Bool
    public var tags: [String]
    public var created_at: Horodatage
    public var updated_at: Horodatage
    // Lot S2 : absents tant que le serveur ne les rend pas.
    public var revision: Int?
    public var folder: Int?
}

public struct NouvelleNote: Encodable, Sendable {
    public var title: String
    public var body_md: String
    public var space: String
    public var tags: [String]
    /// Clé d'envoi (§ 6.1) : un serveur plus ancien l'ignore.
    public var key: String?

    public init(title: String, body_md: String = "", space: String, tags: [String] = [], key: String? = nil) {
        self.title = title
        self.body_md = body_md
        self.space = space
        self.tags = tags
        self.key = key
    }
}

/// `PATCH /notes/{id}` : seuls les champs donnés sont envoyés.
public struct ModifNote: Encodable, Sendable {
    public var title: String?
    /// Remplace tout le texte.
    public var body_md: String?
    /// Ajoute ce texte à la fin, après une ligne vide.
    public var append: String?
    public var pinned: Bool?
    public var space: String?
    public var add_tags: [String]?
    public var remove_tags: [String]?
    /// Lot S2 : 409 si la note a changé depuis cette révision.
    public var revision: Int?

    public init(title: String? = nil, body_md: String? = nil, append: String? = nil, pinned: Bool? = nil,
                space: String? = nil, add_tags: [String]? = nil, remove_tags: [String]? = nil, revision: Int? = nil) {
        self.title = title
        self.body_md = body_md
        self.append = append
        self.pinned = pinned
        self.space = space
        self.add_tags = add_tags
        self.remove_tags = remove_tags
        self.revision = revision
    }
}

/// `POST /notes/{id}/editeur` (lot S1) : adresse de la page de l'éditeur, valable 60 s, une seule fois.
/// `billet` : le billet seul, si le serveur le rend (champ ajouté après la relecture du contrat).
public struct BilletEditeur: Codable, Sendable, Hashable {
    public let url: String
    public let billet: String?
    public let expire_dans: Int
}
