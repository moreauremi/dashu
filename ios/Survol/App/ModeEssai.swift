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
}
