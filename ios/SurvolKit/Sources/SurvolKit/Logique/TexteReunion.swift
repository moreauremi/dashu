// L'essai du module Réunion : dans la version de développement seulement, comme son écran (ios/Survol/Reunion).
#if DEBUG
// Le texte d'une réunion : le définitif s'ajoute, le provisoire se remplace. Le fichier est une suite de lignes JSON,
// ajoutées au fil de l'eau : l'app peut être tuée à tout moment, on relit ce qui est entier.

import Foundation

/// Un passage reconnu, avec ses secondes d'écoute (les pauses ne comptent pas).
public struct Passage: Codable, Sendable, Hashable {
    public let debut: Double
    public let fin: Double
    public let texte: String

    public init(debut: Double, fin: Double, texte: String) {
        self.debut = debut
        self.fin = fin
        self.texte = texte.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

public struct TexteReunion: Sendable, Equatable {
    public private(set) var passages: [Passage] = []
    /// Le dernier passage entendu, tant qu'il peut encore changer.
    public private(set) var provisoire: Passage?

    private struct Ligne: Codable {
        let passage: Passage
        let definitif: Bool
    }

    public init() {}

    /// Relit un fichier. Une ligne coupée par un arrêt brutal se saute ; la suite se lit quand même.
    public init(fichier: Data) {
        for ligne in fichier.split(separator: 0x0A) {
            guard let lue = try? JSONDecoder().decode(Ligne.self, from: Data(ligne)) else { continue }
            recevoir(lue.passage, definitif: lue.definitif)
        }
    }

    /// La ligne à ajouter au fichier.
    public static func ligne(_ passage: Passage, definitif: Bool) -> Data {
        ((try? JSONEncoder().encode(Ligne(passage: passage, definitif: definitif))) ?? Data()) + [0x0A]
    }

    public var vide: Bool { passages.isEmpty && provisoire == nil }

    /// Où s'arrête le texte, en secondes d'écoute.
    public var duree: Double { max(passages.last?.fin ?? 0, provisoire?.fin ?? 0) }

    public mutating func recevoir(_ passage: Passage, definitif: Bool) {
        guard definitif else {
            provisoire = passage.texte.isEmpty ? nil : passage
            return
        }
        provisoire = nil
        if !passage.texte.isEmpty { passages.append(passage) }
    }

    /// L'écoute s'arrête : ce qui restait provisoire devient définitif. Rend ce passage, à écrire dans le fichier.
    public mutating func figer() -> Passage? {
        guard let dernier = provisoire else { return nil }
        recevoir(dernier, definitif: true)
        return dernier
    }

    /// La fin du texte, en passages entiers, pour un résumé qui n'accepte pas tout. Un passage trop long à lui seul se
    /// coupe entre deux mots.
    public func fin(max: Int) -> (texte: String, entier: Bool) {
        var gardes: [String] = []
        var place = max
        for passage in passages.reversed() {
            guard passage.texte.count < place else { break }
            gardes.append(passage.texte)
            place -= passage.texte.count + 1
        }
        if gardes.isEmpty, let dernier = passages.last {
            let bout = dernier.texte.suffix(max)
            guard bout.count < dernier.texte.count else { return (String(bout), passages.count == 1) }
            return (String(bout.drop { !$0.isWhitespace }).trimmingCharacters(in: .whitespaces), false)
        }
        return (gardes.reversed().joined(separator: "\n"), gardes.count == passages.count)
    }
}
#endif
