// Tableaux blancs : `/tableaux` (src/tableaux). 404 tant que le compte n'a pas allumé le module. Le dessin lui-même ne passe
// que par la page web.

import Foundation

/// Un tableau, sans son dessin. Partagé avec les membres de son espace, comme une note.
public struct Tableau: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var title: String
    public var space: String
    public var updated_at: Horodatage
}

public struct NouveauTableau: Encodable, Sendable {
    /// Vide : le serveur le nomme « Sans titre ».
    let title: String
    let space: String

    public init(title: String = "", space: String) {
        self.title = title
        self.space = space
    }
}
