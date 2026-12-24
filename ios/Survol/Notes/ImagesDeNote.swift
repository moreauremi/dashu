import SurvolKit
import SwiftUI

/// Les images d'une note pour la lecture native : reçues avec le jeton de l'app, réduites, gardées dans le cache du compte
/// (protégé, hors sauvegarde, effacé à la déconnexion).
/// raccourci : les images d'anciennes versions d'un fichier restent dans le cache ; à ranger si leur poids se remarque.
@MainActor
final class ImagesDeNote {
    enum Refus: Error {
        case absente
        /// Trop lourde pour partir seule sur le réseau du téléphone : à la personne de la demander.
        case lourde(Int)
    }

    private static let poidsMax = 15 * 1024 * 1024

    /// Pour l'agrandir : l'original, dans l'aperçu du système.
    let ouvreur: OuvreurFichiers
    private let session: Session
    private let locaux: FichiersLocaux
    private let memoire = NSCache<NSNumber, UIImage>()

    init(session: Session) {
        self.session = session
        ouvreur = OuvreurFichiers(session: session)
        locaux = FichiersLocaux(cache: session.client.dossierDuCache)
    }

    func gardee(_ id: Int) -> UIImage? { memoire.object(forKey: id as NSNumber) }

    func charger(_ id: Int, memeLourde: Bool) async throws -> UIImage {
        if let image = gardee(id) { return image }
        let fichier = try await self.fichier(id)
        guard fichier.mime.hasPrefix("image/"), !ModeEssai.actif else { throw Refus.absente }
        let dossier = session.client.dossierDuCache.appending(path: "images-notes")
        let copie = dossier.appending(path: "\(id)-\(fichier.updated_at.instant).jpg")
        if let image = await Self.lire(copie) {
            memoire.setObject(image, forKey: id as NSNumber)
            return image
        }
        guard memeLourde || fichier.size <= Self.poidsMax else { throw Refus.lourde(fichier.size) }
        let recue = try await TelechargeurFichiers.telecharger(session.client, "/files/\(id)/download")
        defer { try? FileManager.default.removeItem(at: recue) }
        guard let image = await Self.lire(recue) else { throw Refus.absente }
        try? locaux.preparer(dossier)
        // Déconnecté pendant la réception : rien ne se récrit sur l'iPhone.
        guard session.etat == .connectee else { throw CancellationError() }
        if let jpeg = await Self.encoder(image), session.etat == .connectee {
            try? jpeg.write(to: copie, options: [.atomic, .completeFileProtectionUnlessOpen])
            locaux.proteger(copie)
        }
        memoire.setObject(image, forKey: id as NSNumber)
        return image
    }

    func agrandir(_ id: Int) {
        Task {
            do {
                ouvreur.ouvrir(try await fichier(id))
            } catch {
                session.noter(error)
                ouvreur.avis = Avis(texte: ((error as? ErreurSurvol) ?? .horsLigne).phrase, sorte: .echec)
            }
        }
    }

    /// La copie de l'iPhone suffit : hors connexion, une image déjà vue se voit encore.
    private func fichier(_ id: Int) async throws -> Fichier {
        let flux: AsyncThrowingStream<Lu<Fichier>, Error> = session.client.lire("/files/\(id)", [:])
        for try await lu in flux { return lu.valeur }
        throw CancellationError()
    }

    /// Hors du fil principal : la note défile pendant ce temps.
    @concurrent private nonisolated static func lire(_ url: URL) async -> UIImage? { await RenduPhoto.reduire(url) }
    @concurrent private nonisolated static func encoder(_ image: UIImage) async -> Data? { image.jpegData(compressionQuality: 0.85) }
}

/// Une image de la note : sa place d'abord, puis elle, en fondu. La toucher l'agrandit.
struct VueImageDeNote: View {
    let image: ImageDeNote
    /// Le texte de remplacement : lu par VoiceOver, jamais affiché.
    let legende: String
    let images: ImagesDeNote

    private enum Etat {
        case attente
        case prete(UIImage)
        case lourde(Int)
        /// `essayer` : le réseau manquait.
        case absente(essayer: Bool)
    }

    @State private var etat: Etat
    @State private var essais = 0

    init(image: ImageDeNote, legende: String, images: ImagesDeNote) {
        self.image = image
        self.legende = legende
        self.images = images
        // Déjà vue : là dès la première image de l'écran.
        _etat = State(initialValue: images.gardee(image.fichier).map { .prete($0) } ?? .attente)
    }

    var body: some View {
        Button(action: toucher) {
            ZStack {
                Jeton.carte
                switch etat {
                case .attente: EmptyView()
                case .prete(let recue): Image(uiImage: recue).resizable().scaledToFit().transition(.opacity)
                case .lourde(let poids): texte("Image de \(poids.enOctets)", "Toucher pour l’afficher", "arrow.down.circle")
                case .absente(let essayer): texte("Image indisponible", essayer ? "Toucher pour réessayer" : nil, "photo")
                }
            }
            .aspectRatio(rapport, contentMode: .fit)
            .frame(maxWidth: .infinity)
            .clipShape(.rect(cornerRadius: 12))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(legende.isEmpty ? "Image" : "Image : \(legende)")
        .accessibilityValue(etatDit)
        .task(id: essais) { await charger() }
    }

    /// Celui de l'image arrivée passe avant celui que dit la note.
    private var rapport: CGFloat {
        if case .prete(let recue) = etat, recue.size.height > 0 { return recue.size.width / recue.size.height }
        return CGFloat(image.rapport ?? 4.0 / 3.0)
    }

    private var etatDit: String {
        switch etat {
        case .attente: "Chargement"
        case .prete: ""
        case .lourde(let poids): "\(poids.enOctets), toucher pour l’afficher"
        case .absente: "Indisponible"
        }
    }

    private func texte(_ titre: String, _ detail: String?, _ symbole: String) -> some View {
        VStack(spacing: 4) {
            Image(systemName: symbole).font(.title3)
            Text(titre).font(.callout)
            if let detail { Text(detail).font(.footnote) }
        }
        .foregroundStyle(Jeton.texte2)
        .multilineTextAlignment(.center)
        .padding(8)
    }

    private func toucher() {
        switch etat {
        case .prete: images.agrandir(image.fichier)
        case .lourde, .absente(essayer: true): essais += 1
        case .attente, .absente: break
        }
    }

    private func charger() async {
        if case .prete = etat { return }
        // Le deuxième essai vient d'un toucher : la personne veut l'image, même lourde.
        do {
            let recue = try await images.charger(image.fichier, memeLourde: essais > 0)
            withAnimation(.smooth(duration: 0.25)) { etat = .prete(recue) }
        } catch ImagesDeNote.Refus.lourde(let poids) {
            etat = .lourde(poids)
        } catch is CancellationError {
            return
        } catch {
            etat = .absente(essayer: (error as? ErreurSurvol)?.serveurInjoignable == true)
        }
    }
}
