import QuickLook
import SurvolKit
import SwiftUI
import UIKit

/// Un fichier posé sur l'iPhone, prêt pour l'aperçu.
struct FichierOuvert: Identifiable {
    let fichier: Fichier
    let url: URL
    /// Ouvert par « Modifier » : l'aperçu demande tout de suite la confirmation.
    var modifier = false
    /// L'aperçu s'ouvre depuis la vignette du fichier, et y revient.
    var id: Int { fichier.id }
}

extension View {
    /// L'aperçu d'un fichier, celui du système (QuickLook) ou la lecture des notes pour du Markdown, en zoom depuis la vignette marquée `matchedTransitionSource(id: fichier.id, in:)`.
    /// `converti` : un fichier Markdown est devenu une note, il n'est plus dans les listes.
    func apercu(
        _ ouvert: Binding<FichierOuvert?>, depuis espaceDeNoms: Namespace.ID,
        session: Session, espaces: EspaceActif, converti: @escaping (Fichier) -> Void
    ) -> some View {
        fullScreenCover(item: ouvert) { pose in
            Group {
                if pose.fichier.estMarkdown {
                    ApercuMarkdown(ouvert: pose, session: session, espaces: espaces, converti: converti) { ouvert.wrappedValue = nil }
                } else {
                    ApercuSysteme(url: pose.url) { ouvert.wrappedValue = nil }.ignoresSafeArea()
                }
            }
            .navigationTransition(.zoom(sourceID: pose.id, in: espaceDeNoms))
        }
    }
}

/// QuickLook dans une pile : `quickLookPreview` ne sait pas s'ouvrir depuis une vue de SwiftUI.
struct ApercuSysteme: UIViewControllerRepresentable {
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
