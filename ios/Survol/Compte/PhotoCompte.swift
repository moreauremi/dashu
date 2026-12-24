import ImageIO
import PhotosUI
import SurvolKit
import SwiftUI

/// La photo du compte : la choisir, la prendre, la supprimer.
struct LignePhoto: View {
    let modele: ModeleCompte
    let reglages: ModeleReglages
    /// Le cache de la photo, écrit ailleurs : reçoit la nouvelle photo, ou `nil` quand elle est supprimée.
    let photoChangee: @MainActor (Data?) async -> Void

    @State private var galerie = false
    @State private var appareil = false
    @State private var supprime = false
    @State private var choix: PhotosPickerItem?
    @State private var prise: URL?
    @State private var aRecadrer: PhotoARecadrer?

    var body: some View {
        Menu {
            Button("Choisir une photo", systemImage: "photo") { galerie = true }
            if AppareilPhoto.disponible {
                Button("Prendre une photo", systemImage: "camera") { appareil = true }
            }
            if reglages.reglages?.has_avatar == true {
                Button("Supprimer la photo", systemImage: "trash", role: .destructive) { supprime = true }.tint(Jeton.danger)
            }
        } label: {
            Label("Modifier la photo", systemImage: "camera")
                .foregroundStyle(Jeton.texte)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
        }
        .photosPicker(isPresented: $galerie, selection: $choix, matching: .images)
        .onChange(of: choix) { _, element in
            guard let element else { return }
            choix = nil
            Task {
                let octets = try? await element.loadTransferable(type: Data.self)
                var image: UIImage?
                if let octets { image = await RenduPhoto.reduire(octets) }
                recadrer(image)
            }
        }
        .fullScreenCover(isPresented: $appareil, onDismiss: { ouvrirLaPrise() }) {
            AppareilPhoto { url in
                prise = url
                appareil = false
            }
            .ignoresSafeArea()
        }
        .sheet(item: $aRecadrer) { photo in
            FeuilleRecadrage(image: photo.image) { await envoyer($0) }
        }
        .confirmationDialog("Supprimer ta photo ?", isPresented: $supprime, titleVisibility: .visible) {
            Button("Supprimer la photo", role: .destructive) {
                Task { if let refus = await envoyer(nil) { reglages.avis = Avis(texte: refus, sorte: .echec) } }
            }
            Button("Annuler", role: .cancel) {}
        }
    }

    private func ouvrirLaPrise() {
        guard let url = prise else { return }
        prise = nil
        Task {
            let image = await RenduPhoto.reduire(url)
            // Le dossier temporaire de cette seule photo : rien ne reste sur l'iPhone.
            try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
            recadrer(image)
        }
    }

    private func recadrer(_ image: UIImage?) {
        if let image {
            aRecadrer = PhotoARecadrer(image: image)
        } else {
            reglages.avis = Avis(texte: "Cette photo n’a pas pu être lue.", sorte: .echec)
        }
    }

    private func envoyer(_ jpeg: Data?) async -> String? {
        if let refus = await modele.changerPhoto(jpeg) { return refus }
        await photoChangee(jpeg)
        await reglages.charger()
        return nil
    }
}

private struct PhotoARecadrer: Identifiable {
    let id = UUID()
    let image: UIImage
}

enum RenduPhoto {
    /// Une photo d'iPhone fait 48 millions de points : on la lit réduite et droite, sans jamais l'ouvrir en entier.
    static func reduire(_ octets: Data) async -> UIImage? {
        CGImageSourceCreateWithData(octets as CFData, nil).flatMap { reduite($0) }
    }

    static func reduire(_ fichier: URL) async -> UIImage? {
        CGImageSourceCreateWithURL(fichier as CFURL, nil).flatMap { reduite($0) }
    }

    private static func reduite(_ source: CGImageSource) -> UIImage? {
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: 2048,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary).map { UIImage(cgImage: $0) }
    }

    /// Le carré gardé, en JPEG de 512 points de côté (le serveur en garde 256, et refuse plus de 2048). Redessinée, la
    /// photo perd ses métadonnées, dont le lieu.
    @MainActor static func jpeg(_ image: UIImage, carre: CGRect, cote: CGFloat = 512) -> Data {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = true
        let echelle = cote / carre.width
        return UIGraphicsImageRenderer(size: CGSize(width: cote, height: cote), format: format).jpegData(withCompressionQuality: 0.85) { _ in
            image.draw(in: CGRect(
                x: -carre.minX * echelle, y: -carre.minY * echelle,
                width: image.size.width * echelle, height: image.size.height * echelle
            ))
        }
    }
}

/// Glisser, pincer, ou le curseur : la photo bouge derrière un cadre carré. Le rond montre ce que les autres verront.
struct FeuilleRecadrage: View {
    let image: UIImage
    let envoyer: @MainActor (Data) async -> String?

    @State private var cadrage: Cadrage
    /// Ce que le geste en cours a déjà déplacé, et le zoom à son début.
    @State private var glisse = CGSize.zero
    @State private var zoomAuDepart: CGFloat?

    init(image: UIImage, envoyer: @escaping @MainActor (Data) async -> String?) {
        self.image = image
        self.envoyer = envoyer
        _cadrage = State(initialValue: Cadrage(image: image.size))
    }

    var body: some View {
        FeuilleReglage(titre: "Recadrer", pret: true, enregistrer: { await envoyer(RenduPhoto.jpeg(image, carre: cadrage.carre)) }) {
            Section {
                GeometryReader { place in cadre(place.size.width) }
                    .aspectRatio(1, contentMode: .fit)
                    .frame(maxWidth: 360)
                    .frame(maxWidth: .infinity)
                    .listRowInsets(EdgeInsets())
                Slider(value: Binding(get: { cadrage.zoom }, set: { cadrage.zoomer($0) }), in: Cadrage.zooms) { Text("Zoom") }
            } footer: {
                Text("Glisse la photo pour la centrer, pince pour zoomer.").foregroundStyle(Jeton.texte2)
            }
        }
        // Glisser la photo vers le bas ne doit pas fermer la feuille.
        .interactiveDismissDisabled()
    }

    private func cadre(_ cote: CGFloat) -> some View {
        let echelle = cote / cadrage.cote
        return Image(uiImage: image)
            .resizable()
            .frame(width: image.size.width * echelle, height: image.size.height * echelle)
            .offset(
                x: (image.size.width / 2 - cadrage.centre.x) * echelle,
                y: (image.size.height / 2 - cadrage.centre.y) * echelle
            )
            .frame(width: cote, height: cote)
            .clipped()
            .overlay { Circle().stroke(.white.opacity(0.8), lineWidth: 2) }
            .contentShape(Rectangle())
            .highPriorityGesture(deplacer(cote).simultaneously(with: pincer))
            .accessibilityLabel("Photo à recadrer")
    }

    private func deplacer(_ cote: CGFloat) -> some Gesture {
        DragGesture(minimumDistance: 1)
            .onChanged { geste in
                cadrage.glisser(dx: geste.translation.width - glisse.width, dy: geste.translation.height - glisse.height, cadre: cote)
                glisse = geste.translation
            }
            .onEnded { _ in glisse = .zero }
    }

    private var pincer: some Gesture {
        MagnifyGesture()
            .onChanged { geste in
                let depart = zoomAuDepart ?? cadrage.zoom
                zoomAuDepart = depart
                cadrage.zoomer(depart * geste.magnification)
            }
            .onEnded { _ in zoomAuDepart = nil }
    }
}
