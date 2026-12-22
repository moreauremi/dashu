import QuickLook
import SwiftUI
import UIKit

/// Un fichier posé sur l'iPhone, prêt pour l'aperçu.
struct FichierOuvert: Identifiable {
    /// Le numéro du fichier : l'aperçu s'ouvre depuis sa vignette, et y revient.
    let id: Int
    let url: URL
}

extension View {
    /// L'aperçu du système (QuickLook), en zoom depuis la vignette marquée `matchedTransitionSource(id: fichier.id, in:)`.
    func apercu(_ ouvert: Binding<FichierOuvert?>, depuis espaceDeNoms: Namespace.ID) -> some View {
        fullScreenCover(item: ouvert) { fichier in
            ApercuSysteme(url: fichier.url) { ouvert.wrappedValue = nil }
                .ignoresSafeArea()
                .navigationTransition(.zoom(sourceID: fichier.id, in: espaceDeNoms))
        }
    }
}

/// QuickLook dans une pile : `quickLookPreview` ne sait pas s'ouvrir depuis une vue de SwiftUI.
private struct ApercuSysteme: UIViewControllerRepresentable {
    let url: URL
    let fermer: () -> Void

    func makeUIViewController(context: Context) -> UINavigationController {
        let apercu = QLPreviewController()
        apercu.dataSource = context.coordinator
        apercu.navigationItem.leftBarButtonItem = UIBarButtonItem(systemItem: .close, primaryAction: UIAction { _ in fermer() })
        return UINavigationController(rootViewController: apercu)
    }

    func updateUIViewController(_ pile: UINavigationController, context: Context) {}

    func makeCoordinator() -> Source { Source(url: url) }

    @MainActor final class Source: NSObject, QLPreviewControllerDataSource {
        let url: URL
        init(url: URL) { self.url = url }
        func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }
        func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> any QLPreviewItem { url as NSURL }
    }
}
