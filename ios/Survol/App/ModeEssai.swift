import Foundation

/// `-essai` (version de développement seulement) : l'app se construit sans
/// serveur ni compte, sur les données d'essai de SurvolKit.
enum ModeEssai {
    static var actif: Bool {
        #if DEBUG
        CommandLine.arguments.contains("-essai")
        #else
        false
        #endif
    }

    /// `-essai-barre dashboard,tasks` : les onglets, sans passer par Réglages.
    static var barre: [String]? {
        #if DEBUG
        guard actif else { return nil }
        return UserDefaults.standard.string(forKey: "essai-barre")?.split(separator: ",").map(String.init)
        #else
        return nil
        #endif
    }
}
