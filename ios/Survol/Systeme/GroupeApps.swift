import Foundation

/// Le dossier commun à l'app et au widget. Fichier compilé dans les deux cibles.
enum GroupeApps {
    /// `nil` si l'app est signée sans groupe d'apps (`SURVOL_DROITS` vide) : l'app marche, le widget invite à l'ouvrir.
    static var dossier: URL? {
        guard let groupe = Bundle.main.object(forInfoDictionaryKey: "SurvolGroupe") as? String else { return nil }
        return FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: groupe)
    }
}
