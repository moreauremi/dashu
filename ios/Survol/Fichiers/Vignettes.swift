import SurvolKit
import SwiftUI
import UIKit

/// Les vignettes du serveur (`/files/{id}/thumb`), gardées en mémoire et dans le cache du compte : la déconnexion les emporte.
/// Un fichier modifié a une nouvelle clé.
/// raccourci : les vignettes d'anciennes versions restent dans le cache ; à ranger si leur poids se remarque.
@MainActor
final class Vignettes {
    private let session: Session
    private var client: ClientAPI { session.client }
    private let locaux: FichiersLocaux
    private let memoire = NSCache<NSString, UIImage>()
    /// Le serveur n'en a pas (encore) : on ne redemande pas à chaque passage de la ligne.
    private var absentes: [String: Date] = [:]
    private var enCours: [String: Task<UIImage?, Never>] = [:]

    init(session: Session) {
        self.session = session
        locaux = FichiersLocaux(cache: session.client.dossierDuCache)
    }

    private static func cle(_ fichier: Fichier) -> String { "\(fichier.id)-\(fichier.updated_at.instant)" }

    func gardee(_ fichier: Fichier) -> UIImage? { memoire.object(forKey: Self.cle(fichier) as NSString) }

    func charger(_ fichier: Fichier) async -> UIImage? {
        if let image = gardee(fichier) { return image }
        let cle = Self.cle(fichier)
        guard Self.possible(fichier), !ModeEssai.actif else { return nil }
        if let date = absentes[cle], Date().timeIntervalSince(date) < 60 { return nil }
        if let tache = enCours[cle] { return await tache.value }
        // À part de la ligne : faire défiler la liste n'annule pas une vignette à moitié reçue.
        let tache = Task { await recevoir(fichier.id, cle) }
        enCours[cle] = tache
        let image = await tache.value
        enCours[cle] = nil
        if let image { memoire.setObject(image, forKey: cle as NSString) }
        return image
    }

    private static func possible(_ fichier: Fichier) -> Bool {
        [.image, .video, .pdf].contains(TypeFichier(mime: fichier.mime))
    }

    private func recevoir(_ id: Int, _ cle: String) async -> UIImage? {
        let dossier = client.dossierDuCache.appending(path: "vignettes")
        let destination = dossier.appending(path: "\(cle).jpg")
        if let image = await Self.lire(destination) { return image }
        do {
            let recu = try await TelechargeurFichiers.telecharger(client, "/files/\(id)/thumb")
            defer { try? FileManager.default.removeItem(at: recu) }
            // Déconnecté pendant la réception : rien ne se récrit sur l'iPhone.
            guard session.etat == .connectee else { return nil }
            try locaux.preparer(dossier)
            try? FileManager.default.removeItem(at: destination)
            try FileManager.default.moveItem(at: recu, to: destination)
            locaux.proteger(destination)
        } catch {
            // Sans vignette, l'icône reste : rien à dire.
            if case ErreurSurvol.refus = error { absentes[cle] = Date() }
            return nil
        }
        return await Self.lire(destination)
    }

    /// Lue et décodée hors du fil principal : la liste défile pendant ce temps.
    @concurrent private nonisolated static func lire(_ fichier: URL) async -> UIImage? {
        guard let image = UIImage(contentsOfFile: fichier.path(percentEncoded: false)) else { return nil }
        return await image.byPreparingForDisplay()
    }
}

/// L'icône du type, que la vignette remplace en fondu, à la même place et à la même taille. Pendant un téléchargement,
/// un anneau se remplit autour.
struct VignetteFichier: View {
    let fichier: Fichier
    let vignettes: Vignettes?
    /// De 0 à 1 pendant que ce fichier arrive ; `nil` sinon.
    let progression: Double?

    @State private var image: UIImage?
    @ScaledMetric(relativeTo: .body) private var taille: CGFloat = 36

    init(fichier: Fichier, vignettes: Vignettes?, progression: Double? = nil) {
        self.fichier = fichier
        self.vignettes = vignettes
        self.progression = progression
        // Déjà vue : là dès la première image de la ligne.
        _image = State(initialValue: vignettes?.gardee(fichier))
    }

    var body: some View {
        ZStack {
            if let image {
                Image(uiImage: image).resizable().scaledToFill().transition(.opacity)
            } else {
                Image(systemName: TypeFichier(mime: fichier.mime).symbole)
                    .font(.title3)
                    .foregroundStyle(Jeton.texte2)
                    .transition(.opacity)
            }
        }
        .frame(width: taille, height: taille)
        .clipShape(.rect(cornerRadius: 6))
        .opacity(progression == nil ? 1 : 0.35)
        .overlay {
            if let progression {
                Circle()
                    .trim(from: 0, to: max(0.04, progression))
                    .stroke(.tint, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                    .padding(6)
                    .transition(.opacity)
            }
        }
        .animation(.smooth, value: progression)
        .accessibilityHidden(true)
        .task(id: fichier.updated_at) {
            guard let recue = await vignettes?.charger(fichier), !Task.isCancelled, recue !== image else { return }
            withAnimation(.smooth(duration: 0.25)) { image = recue }
        }
    }
}
