#if DEBUG
import Foundation
import SurvolKit

/// Le texte de la réunion en cours, dans un seul fichier. Il vit dans le cache du compte : la déconnexion l'efface avec lui.
/// Rien d'autre n'est écrit : le son ne passe jamais par ici.
@MainActor
final class JournalReunion {
    private let dossier: URL
    private var fichier: URL { dossier.appending(path: "essai.jsonl") }
    /// Ouvert du départ à la fin : `completeUnlessOpen` interdit de le rouvrir quand l'iPhone est verrouillé.
    private var ouvert: FileHandle?

    init(cache: URL) { dossier = cache.appending(path: "reunion") }

    func lire() -> TexteReunion { TexteReunion(fichier: (try? Data(contentsOf: fichier)) ?? Data()) }

    func ouvrir() throws {
        guard ouvert == nil else { return }
        let protection: [FileAttributeKey: Any] = [.protectionKey: FileProtectionType.completeUnlessOpen]
        try FileManager.default.createDirectory(at: dossier, withIntermediateDirectories: true, attributes: protection)
        var dossier = dossier
        var valeurs = URLResourceValues()
        valeurs.isExcludedFromBackup = true
        try dossier.setResourceValues(valeurs)
        let chemin = fichier.path(percentEncoded: false)
        if !FileManager.default.fileExists(atPath: chemin) {
            FileManager.default.createFile(atPath: chemin, contents: nil, attributes: protection)
        }
        let poignee = try FileHandle(forWritingTo: fichier)
        try poignee.seekToEnd()
        // Une ligne coupée par un arrêt brutal ne doit pas abîmer la suivante.
        try poignee.write(contentsOf: Data([0x0A]))
        ouvert = poignee
    }

    func ecrire(_ passage: Passage, definitif: Bool) throws {
        try ouvert?.write(contentsOf: TexteReunion.ligne(passage, definitif: definitif))
    }

    func fermer() {
        try? ouvert?.close()
        ouvert = nil
    }

    func effacer() throws {
        fermer()
        guard FileManager.default.fileExists(atPath: dossier.path(percentEncoded: false)) else { return }
        try FileManager.default.removeItem(at: dossier)
    }
}
#endif
