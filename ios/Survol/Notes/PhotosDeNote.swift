import Observation
import PhotosUI
import SurvolKit
import SwiftUI

/// Les photos qu'on met dans une note. L'app les envoie par sa file (`EnvoisEnCours`) ; la page ne reçoit que le numéro du
/// fichier. Une photo reste au journal jusqu'à ce que le texte de la note la contienne : app tuée ou réseau coupé, elle se
/// pose à la prochaine ouverture.
@Observable @MainActor
final class PhotosDeNote {
    enum Selecteur { case question, galerie, appareil }

    /// La page sait recevoir des photos.
    private(set) var possible = false
    var selecteur: Selecteur?

    /// À dire à la personne.
    @ObservationIgnored var dire: (String) -> Void = { _ in }
    /// Une image vient d'entrer dans la note.
    @ObservationIgnored var posee: () -> Void = {}

    @ObservationIgnored private let note: Int
    @ObservationIgnored private let editeur: EditeurWeb
    @ObservationIgnored private let envois: EnvoisEnCours
    /// Ce que la page sait de chaque photo.
    @ObservationIgnored private var dites: [UUID: PhotoEnRoute.Etat] = [:]
    @ObservationIgnored private var tour: Task<Void, Never>?

    init(note: Int, editeur: EditeurWeb, envois: EnvoisEnCours) {
        self.note = note
        self.editeur = editeur
        self.envois = envois
    }

    // MARK: Choisir

    /// Les fichiers sont des copies temporaires à nous, chacune dans son dossier.
    func ajouter(_ sources: [URL], espace: String) async {
        let nom = NomsFichiers.decouper(AppareilPhoto.Coordinateur.nom())
        for (rang, source) in sources.enumerated() {
            let prete = await Self.preparer(source)
            try? FileManager.default.removeItem(at: source.deletingLastPathComponent())
            guard let prete else {
                dire("Cette photo n’a pas pu être lue.")
                continue
            }
            let suite = rang == 0 ? "" : " \(rang + 1)"
            let ajoutes = envois.ajouter(
                [SourceEnvoi(url: prete.url, nom: nom.base + suite + nom.extension, effacerApres: true)],
                dans: Lieu(espace: espace, dossier: nil), stockage: nil,
                place: PlaceDansNote(note: note, largeur: prete.largeur, hauteur: prete.hauteur)
            )
            if ajoutes.isEmpty, let refus = envois.avis?.texte {
                envois.avis = nil
                dire(refus)
            }
        }
    }

    /// Droite, 2 048 points au plus, en JPEG : le site n'affiche pas le HEIC. Redessinée, elle perd ses métadonnées, dont le
    /// lieu : tous ceux qui lisent la note peuvent télécharger le fichier.
    @concurrent private nonisolated static func preparer(_ source: URL) async -> (url: URL, largeur: Int, hauteur: Int)? {
        guard let image = await RenduPhoto.reduire(source), let points = image.cgImage, let jpeg = image.jpegData(compressionQuality: 0.85)
        else { return nil }
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString).jpg")
        do { try jpeg.write(to: url, options: [.atomic, .completeFileProtectionUnlessOpen]) } catch { return nil }
        return (url, points.width, points.height)
    }

    // MARK: Avec la page

    /// Une page neuve ne sait rien des photos d'avant.
    func pagePrete() {
        dites = [:]
        Task {
            possible = await editeur.photosNatives()
            accorder()
        }
    }

    func recevoir(_ action: MessagePont.ActionPhoto) {
        switch action {
        case .choisir: selecteur = .question
        case .reessayer(let cle): envois.reessayer(cle)
        case .retirer(let cle): envois.retirer(cle)
        }
    }

    /// Ce texte est au serveur, ou dans le brouillon de l'iPhone : les photos qu'il contient sont arrivées à bon port.
    func ecrit(_ md: String) {
        for photo in envois.photos(de: note) {
            if case .arrivee(let fichier) = photo.etat, ImageDeNote.dans(md, fichier: fichier) { envois.posee(photo.cle) }
        }
    }

    /// Dit à la page ce qui a changé. Un tour à la fois, dans l'ordre ; ce qu'elle refuse (note figée) se redit au suivant.
    func accorder() {
        let avant = tour
        tour = Task {
            await avant?.value
            await faireLeTour()
        }
    }

    private func faireLeTour() async {
        guard possible else { return }
        for photo in envois.photos(de: note) where dites[photo.cle] != photo.etat {
            // Le repère d'abord : sans lui, la page ne connaît pas la clé.
            if dites[photo.cle] == nil || photo.etat == .enRoute {
                guard await editeur.photo(photo) else { continue }
            }
            switch photo.etat {
            case .enRoute:
                break
            case .echec(let raison):
                guard await editeur.photoEchouee(photo) else { continue }
                dire(raison)
            case .arrivee(let fichier):
                guard await editeur.photoEnvoyee(photo, fichier: fichier) else { continue }
                posee()
            }
            dites[photo.cle] = photo.etat
        }
    }
}

// MARK: Choisir ou prendre

/// Dans la barre de format.
struct MenuPhoto: View {
    let photos: PhotosDeNote

    var body: some View {
        Menu {
            ChoixPhoto(photos: photos)
        } label: {
            Image(systemName: "photo.badge.plus")
                .font(.body)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(.rect)
        }
        .accessibilityLabel("Ajouter une photo")
        .accessibilityShowsLargeContentViewer { Label("Ajouter une photo", systemImage: "photo.badge.plus") }
    }
}

private struct ChoixPhoto: View {
    let photos: PhotosDeNote

    var body: some View {
        if AppareilPhoto.disponible {
            Button("Prendre une photo", systemImage: "camera") { photos.selecteur = .appareil }
        }
        Button("Choisir une photo", systemImage: "photo.on.rectangle") { photos.selecteur = .galerie }
    }
}

/// Les sélecteurs du système, puis le retour au texte.
struct SelecteursDePhoto: ViewModifier {
    let photos: PhotosDeNote
    let ajouter: @MainActor ([URL]) async -> Void
    @State private var choix: [PhotosPickerItem] = []

    func body(content: Content) -> some View {
        content
            .confirmationDialog("Ajouter une photo", isPresented: montre(.question), titleVisibility: .visible) { ChoixPhoto(photos: photos) }
            // Sans demander l'accès à la photothèque : le sélecteur ne donne que les photos choisies.
            .photosPicker(isPresented: montre(.galerie), selection: $choix, maxSelectionCount: 10, matching: .images)
            .onChange(of: choix) { _, choisies in
                guard !choisies.isEmpty else { return }
                choix = []
                Task {
                    var urls: [URL] = []
                    for photo in choisies {
                        if let fichier = try? await photo.loadTransferable(type: FichierDePhotos.self) { urls.append(fichier.url) }
                    }
                    if urls.count < choisies.count { photos.dire("Une photo n’a pas pu être lue.") }
                    await ajouter(urls)
                }
            }
            .fullScreenCover(isPresented: montre(.appareil)) {
                AppareilPhoto { url in
                    photos.selecteur = nil
                    if let url { Task { await ajouter([url]) } }
                }
                .ignoresSafeArea()
            }
    }

    /// Fermer la question après un choix n'efface pas ce choix.
    private func montre(_ selecteur: PhotosDeNote.Selecteur) -> Binding<Bool> {
        Binding(
            get: { photos.selecteur == selecteur },
            set: { oui in
                if oui { photos.selecteur = selecteur } else if photos.selecteur == selecteur { photos.selecteur = nil }
            }
        )
    }
}
