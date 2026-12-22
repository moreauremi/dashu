// Une image du compte dans une note : `![légende](/files/12/raw#1600x1200)`. Toute autre adresse reste du texte : la note
// d'un camarade ne fait partir aucune demande vers un autre site (exigence 12).

public struct ImageDeNote: Hashable, Sendable {
    public let fichier: Int
    /// Largeur sur hauteur, pour garder sa place à l'image. Écrite dans la note, donc un camarade peut la truquer :
    /// `nil` si elle est absente ou absurde.
    public let rapport: Double?

    public init?(_ adresse: String) {
        let parts = adresse.split(separator: "#", maxSplits: 1, omittingEmptySubsequences: false)
        guard let chemin = parts.first, chemin.hasPrefix("/files/"), chemin.hasSuffix("/raw"),
              let fichier = Self.entier(chemin.dropFirst(7).dropLast(4))
        else { return nil }
        self.fichier = fichier
        guard parts.count == 2 else {
            rapport = nil
            return
        }
        let cotes = parts[1].split(separator: "x", omittingEmptySubsequences: false).map { Self.entier($0) }
        guard cotes.count == 2, let largeur = cotes[0], let hauteur = cotes[1] else { return nil }
        let rapport = Double(largeur) / Double(hauteur)
        self.rapport = max(largeur, hauteur) <= 20_000 && (0.125...8).contains(rapport) ? rapport : nil
    }

    /// La note contient-elle ce fichier ?
    public static func dans(_ markdown: String, fichier: Int) -> Bool { markdown.contains("/files/\(fichier)/raw") }

    private static func entier(_ texte: Substring) -> Int? {
        guard texte.count <= 15, texte.utf8.allSatisfy({ (48...57).contains($0) }), let n = Int(texte), n > 0 else { return nil }
        return n
    }
}
