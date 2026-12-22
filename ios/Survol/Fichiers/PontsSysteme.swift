import SwiftUI
import UIKit

/// La feuille de partage du système (`UIActivityViewController`) : la seule façon d'ouvrir la feuille depuis un geste
/// qui doit d'abord télécharger le fichier (`ShareLink` exige l'élément tout de suite).
struct FeuillePartage: UIViewControllerRepresentable {
    let url: URL

    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: [url], applicationActivities: nil)
    }

    func updateUIViewController(_ controleur: UIActivityViewController, context: Context) {}
}

/// « Enregistrer dans Fichiers » : le sélecteur d'export du système copie le fichier là où la personne le choisit.
struct EnregistrerDansFichiers: UIViewControllerRepresentable {
    let url: URL
    let fini: () -> Void

    func makeUIViewController(context: Context) -> UIDocumentPickerViewController {
        let c = UIDocumentPickerViewController(forExporting: [url], asCopy: true)
        c.delegate = context.coordinator
        return c
    }

    func updateUIViewController(_ controleur: UIDocumentPickerViewController, context: Context) {}

    func makeCoordinator() -> Coordinateur { Coordinateur(fini: fini) }

    @MainActor final class Coordinateur: NSObject, UIDocumentPickerDelegate {
        let fini: () -> Void
        init(fini: @escaping () -> Void) { self.fini = fini }
        func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) { fini() }
        func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) { fini() }
    }
}

/// L'appareil photo du système, pour une photo (pas de vidéo : pas besoin du micro). Il demande l'accès à l'appareil photo
/// la première fois, avec `NSCameraUsageDescription`. Sans appareil (simulateur), `disponible` est faux.
struct AppareilPhoto: UIViewControllerRepresentable {
    static var disponible: Bool { UIImagePickerController.isSourceTypeAvailable(.camera) }

    /// Reçoit une copie temporaire en JPEG, ou rien si la personne a fermé l'appareil.
    let fini: (URL?) -> Void

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let c = UIImagePickerController()
        c.sourceType = .camera
        c.mediaTypes = ["public.image"]
        c.delegate = context.coordinator
        return c
    }

    func updateUIViewController(_ controleur: UIImagePickerController, context: Context) {}

    func makeCoordinator() -> Coordinateur { Coordinateur(fini: fini) }

    @MainActor final class Coordinateur: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        let fini: (URL?) -> Void
        init(fini: @escaping (URL?) -> Void) { self.fini = fini }

        func imagePickerController(_ picker: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
            guard let image = info[.originalImage] as? UIImage else { return fini(nil) }
            Task { fini(await Self.ranger(image)) }
        }

        /// Hors du fil principal : une photo entière prend du temps à encoder.
        @concurrent private nonisolated static func ranger(_ image: UIImage) async -> URL? {
            guard let octets = image.jpegData(compressionQuality: 0.9) else { return nil }
            let dossier = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
            let url = dossier.appendingPathComponent(nom())
            do {
                try FileManager.default.createDirectory(at: dossier, withIntermediateDirectories: true)
                try octets.write(to: url, options: [.atomic, .completeFileProtectionUnlessOpen])
                return url
            } catch {
                return nil
            }
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { fini(nil) }

        /// « Photo 2026-12-22 10.41.07.jpg » : sans « / » ni « : », que le serveur retirerait.
        nonisolated static func nom() -> String {
            let f = DateFormatter()
            f.locale = Locale(identifier: "en_US_POSIX")
            f.dateFormat = "yyyy-MM-dd HH.mm.ss"
            return "Photo \(f.string(from: Date())).jpg"
        }
    }
}
