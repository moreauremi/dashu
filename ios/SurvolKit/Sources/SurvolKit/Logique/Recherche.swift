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

    /// Ce que le serveur trouve en plus vient à la suite : ce qui est déjà à l'écran ne change ni de place ni de texte.
    public static func completer<T: Identifiable>(_ ici: [T], avec serveur: [T]) -> [T] {
        let deja = Set(ici.map(\.id))
        return ici + serveur.filter { !deja.contains($0.id) }
    }
}
