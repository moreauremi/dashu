import Foundation

/// Les fichiers écrits pour la feuille de partage. À effacer au lancement et à la déconnexion : sans cela, une copie de
/// la note survit dans `tmp` jusqu'au ménage du système.
enum Partage {
    static let dossier = URL.temporaryDirectory.appending(path: "partage")

    /// Le titre vient peut-être d'un camarade : il ne choisit pas l'emplacement du fichier.
    static func ecrire(titre: String, md: String) throws -> URL {
        let nom = titre.replacing(/[\/:\\\p{Cc}]/, with: " ").trimmingCharacters(in: CharacterSet(charactersIn: ". ")).prefix(80)
        try FileManager.default.createDirectory(at: dossier, withIntermediateDirectories: true)
        let fichier = dossier.appending(path: "\(nom.isEmpty ? "Note" : String(nom)).md")
        try Data(md.utf8).write(to: fichier, options: [.atomic, .completeFileProtectionUnlessOpen])
        return fichier
    }

    static func effacer() { try? FileManager.default.removeItem(at: dossier) }
}
