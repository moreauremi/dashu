// La recherche dans ce que l'app a déjà : tâches, événements, et données d'essai.

import Foundation

public enum Recherche {
    /// Les mots tapés, sans ponctuation, comme `fts_query` (src/notes/mod.rs).
    public static func mots(_ texte: String) -> [String] {
        texte.split { !$0.isLetter && !$0.isNumber }.map(String.init)
    }

    /// Tous les mots se trouvent dans l'un des champs, sans tenir compte des accents ni des majuscules.
    public static func correspond(_ mots: [String], _ champs: [String]) -> Bool {
        let texte = champs.joined(separator: "\n")
        return mots.allSatisfy { texte.range(of: $0, options: [.caseInsensitive, .diacriticInsensitive]) != nil }
    }
}
