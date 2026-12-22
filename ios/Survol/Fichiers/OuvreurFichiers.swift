import Foundation
import Observation
import SurvolKit
import UIKit

/// Pose un fichier du serveur sur le téléphone pour l'ouvrir, un à la fois. Fichiers et la recherche s'en servent :
/// la recherche n'a pas besoin de `ModeleFichiers`, qui reprendrait les envois en attente une seconde fois.
@Observable @MainActor
final class OuvreurFichiers {
    /// Un téléchargement en cours ; on peut l'annuler.
    private(set) var telechargement: Fichier?
    /// De 0 à 1.
    private(set) var progression = 0.0
    /// L'attente se sent : le moment de proposer « Annuler ». L'anneau de la vignette, lui, est là dès le toucher.
    private(set) var lent = false
    /// Ouvert par QuickLook, et l'avis d'un échec : pour un écran qui n'a pas les siens.
    var apercu: FichierOuvert?
    var avis: Avis?

    @ObservationIgnored private let session: Session
    @ObservationIgnored private let locaux: FichiersLocaux
    @ObservationIgnored private var tache: Task<Void, Never>?

    init(session: Session) {
        self.session = session
        locaux = FichiersLocaux(cache: session.client.dossierDuCache)
    }

    func ouvrir(_ fichier: Fichier) { telecharger(fichier, echec: { self.avis = $0 }, suite: { self.apercu = FichierOuvert(fichier: fichier, url: $0) }) }

    func annuler() {
        tache?.cancel()
        tache = nil
        telechargement = nil
        lent = false
    }

    func telecharger(
        _ fichier: Fichier, echec: @escaping @MainActor (Avis) -> Void, suite: @escaping @MainActor (URL) -> Void
    ) {
        guard telechargement == nil else { return }
        // Déjà ouvert plus tôt : l'aperçu suit le doigt, sans passer par une attente.
        let destination = self.destination(fichier)
        if FileManager.default.fileExists(atPath: destination.path) { return suite(destination) }
        telechargement = fichier
        progression = 0
        tache = Task {
            let attente = Task {
                try? await Task.sleep(for: .milliseconds(700))
                if !Task.isCancelled { lent = true }
            }
            // Annulé, un autre a pu commencer : sa ligne reste.
            defer {
                attente.cancel()
                if !Task.isCancelled {
                    telechargement = nil
                    lent = false
                }
            }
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

    private func destination(_ fichier: Fichier) -> URL {
        locaux.destination(id: fichier.id, modifie: fichier.updated_at.instant, nom: fichier.name)
    }

    /// Téléchargé vers un fichier, jamais en mémoire.
    private func recevoir(_ fichier: Fichier) async throws -> URL {
        let destination = self.destination(fichier)
        try locaux.preparer(destination.deletingLastPathComponent())
        if ModeEssai.actif {
            try Self.fichierDEssai(fichier).write(to: destination, options: .atomic)
        } else {
            let temporaire = try await TelechargeurFichiers.telecharger(session.client, "/files/\(fichier.id)/download") { part in
                Task { @MainActor in self.avancer(part) }
            }
            // Annulé ou déconnecté pendant la réception : rien ne se récrit sur l'iPhone.
            guard !Task.isCancelled, session.etat == .connectee else {
                try? FileManager.default.removeItem(at: temporaire)
                throw CancellationError()
            }
            do { try FileManager.default.moveItem(at: temporaire, to: destination) } catch {
                try? FileManager.default.removeItem(at: temporaire)
                throw error
            }
        }
        locaux.proteger(destination)
        return destination
    }

    /// Un pas de 2 % suffit à l'œil.
    private func avancer(_ part: Double) {
        if part - progression > 0.02 { progression = part }
    }

    /// Mode d'essai : un vrai PDF d'une page pour un PDF, du texte pour le reste.
    private static func fichierDEssai(_ fichier: Fichier) -> Data {
        let texte = "Fichier d’essai : \(fichier.name)\n"
        guard TypeFichier(mime: fichier.mime) == .pdf else { return Data(texte.utf8) }
        return UIGraphicsPDFRenderer(bounds: CGRect(x: 0, y: 0, width: 595, height: 842)).pdfData { page in
            page.beginPage()
            texte.draw(in: CGRect(x: 60, y: 80, width: 475, height: 700), withAttributes: [.font: UIFont.systemFont(ofSize: 28)])
        }
    }
}
