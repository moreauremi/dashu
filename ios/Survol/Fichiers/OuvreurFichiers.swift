import Foundation
import Observation
import SurvolKit

/// Pose un fichier du serveur sur le téléphone pour l'ouvrir, un à la fois. Fichiers et la recherche s'en servent :
/// la recherche n'a pas besoin de `ModeleFichiers`, qui reprendrait les envois en attente une seconde fois.
@Observable @MainActor
final class OuvreurFichiers {
    /// Un téléchargement en cours ; on peut l'annuler.
    private(set) var telechargement: Fichier?
    /// Ouvert par QuickLook, et l'avis d'un échec : pour un écran qui n'a pas les siens.
    var apercu: URL?
    var avis: Avis?

    @ObservationIgnored private let session: Session
    @ObservationIgnored private let locaux: FichiersLocaux
    @ObservationIgnored private var tache: Task<Void, Never>?

    init(session: Session) {
        self.session = session
        locaux = FichiersLocaux(cache: session.client.dossierDuCache)
    }

    func ouvrir(_ fichier: Fichier) { telecharger(fichier, echec: { self.avis = $0 }, suite: { self.apercu = $0 }) }

    func annuler() {
        tache?.cancel()
        tache = nil
        telechargement = nil
    }

    func telecharger(
        _ fichier: Fichier, echec: @escaping @MainActor (Avis) -> Void, suite: @escaping @MainActor (URL) -> Void
    ) {
        guard telechargement == nil else { return }
        telechargement = fichier
        tache = Task {
            // Annulé, un autre a pu commencer : sa ligne reste.
            defer { if !Task.isCancelled { telechargement = nil } }
            do {
                let url = try await recevoir(fichier)
                if !Task.isCancelled { suite(url) }
            } catch {
                guard !Task.isCancelled, !(error is CancellationError) else { return }
                session.noter(error)
                echec(Avis(texte: ((error as? ErreurSurvol) ?? .horsLigne).phrase, sorte: .echec))
            }
        }
    }

    /// Le fichier sur le téléphone : déjà là (ouvert plus tôt dans ce lancement), ou téléchargé vers un fichier, jamais en mémoire.
    private func recevoir(_ fichier: Fichier) async throws -> URL {
        let destination = locaux.destination(id: fichier.id, modifie: fichier.updated_at.instant, nom: fichier.name)
        if FileManager.default.fileExists(atPath: destination.path) { return destination }
        try locaux.preparer(destination.deletingLastPathComponent())
        if ModeEssai.actif {
            try Data("Fichier d’essai : \(fichier.name)\n".utf8).write(to: destination, options: .atomic)
        } else {
            let temporaire = try await TelechargeurFichiers.telecharger(session.client, "/files/\(fichier.id)/download")
            do { try FileManager.default.moveItem(at: temporaire, to: destination) } catch {
                try? FileManager.default.removeItem(at: temporaire)
                throw error
            }
        }
        locaux.proteger(destination)
        return destination
    }
}
