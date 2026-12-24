import Foundation
import SurvolKit

/// Le jeton qu'il ne faut plus utiliser : celui d'une installation précédente (le trousseau survit à la suppression de
/// l'app), ou celui d'une déconnexion que le trousseau a refusé d'effacer. Il passe à l'entrée « à révoquer ».
///
/// Des fichiers vides servent de marques. Pas `UserDefaults` : avant le premier déverrouillage il se lit comme vide,
/// et l'app effacerait une bonne session.
struct Menage {
    let coffre: any Coffre
    let dossier: URL

    private var installee: URL { dossier.appending(path: "installee") }
    private var aEffacer: URL { dossier.appending(path: "effacement-demande") }

    /// Faux si le trousseau a refusé : rien n'est marqué comme fait, on recommencera.
    func faire() -> Bool {
        guard !existe(installee) || existe(aEffacer) else { return true }
        do {
            if let jeton = try coffre.lire(.renouvellement) {
                try coffre.mettreARevoquer(jeton)
                try coffre.ecrire(nil, .renouvellement)
            }
        } catch { return false }
        poser(installee)
        effacementFait()
        return true
    }

    /// Le jeton du trousseau est désormais le bon, même si `faire()` n'avait encore rien pu marquer.
    func connexionReussie() {
        poser(installee)
        effacementFait()
    }

    private var doute: URL { dossier.appending(path: "suppression-en-doute") }

    /// La suppression du compte est restée sans réponse (`Session.suppressionEnDoute`).
    var enDoute: Bool { existe(doute) }
    func douter(_ oui: Bool) { if oui { poser(doute) } else { try? FileManager.default.removeItem(at: doute) } }

    func effacementDemande() { poser(aEffacer) }
    func effacementFait() { try? FileManager.default.removeItem(at: aEffacer) }

    private func existe(_ marque: URL) -> Bool { FileManager.default.fileExists(atPath: marque.path(percentEncoded: false)) }

    private func poser(_ marque: URL) {
        try? FileManager.default.createDirectory(at: dossier, withIntermediateDirectories: true)
        try? Data().write(to: marque, options: .noFileProtection)
    }
}
