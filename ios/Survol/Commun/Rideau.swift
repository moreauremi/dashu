import SwiftUI
import UIKit

/// Exigence 23 : dans le sélecteur d'apps, aucune note ni tâche ne reste visible. Dès que la scène n'est plus active, une
/// fenêtre à part la recouvre, au-dessus des feuilles, des alertes et du clavier de l'app (une vue SwiftUI resterait dessous).
@MainActor
final class Rideau {
    private var fenetres: [ObjectIdentifier: UIWindow] = [:]
    private var ecoutes: [any NSObjectProtocol] = []
    /// Le champ où l'on écrivait : le clavier y revient avec l'app.
    private weak var champ: UIView?

    init() {
        ecouter(UIScene.willDeactivateNotification) { $0.baisser(sur: $1) }
        ecouter(UIScene.didActivateNotification) { $0.lever(de: $1) }
        ecouter(UIScene.didDisconnectNotification) { $0.lever(de: $1) }
    }

    /// Sans file d'attente : le rideau est posé avant que le système prenne son image.
    private func ecouter(_ nom: Notification.Name, _ action: @escaping @MainActor (Rideau, UIWindowScene) -> Void) {
        ecoutes.append(NotificationCenter.default.addObserver(forName: nom, object: nil, queue: nil) { [weak self] avis in
            // UIKit envoie ces avis sur le fil principal.
            nonisolated(unsafe) let objet = avis.object
            MainActor.assumeIsolated {
                if let self, let scene = objet as? UIWindowScene { action(self, scene) }
            }
        })
    }

    func fenetre(de scene: UIWindowScene) -> UIWindow? { fenetres[ObjectIdentifier(scene)] }

    func baisser(sur scene: UIWindowScene) {
        guard fenetre(de: scene) == nil else { return }
        let fenetre = UIWindow(windowScene: scene)
        fenetre.windowLevel = .alert + 1
        // Le thème choisi dans les réglages ne concerne que la fenêtre de l'app.
        if let app = scene.keyWindow {
            fenetre.overrideUserInterfaceStyle = app.traitCollection.userInterfaceStyle
            // Le clavier est au-dessus de toutes nos fenêtres, et ses suggestions montrent le mot en cours.
            champ = app.champEnCours
            UIView.performWithoutAnimation { _ = app.endEditing(true) }
        }
        fenetre.rootViewController = UIHostingController(rootView: EcranNeutre())
        fenetre.isHidden = false
        fenetre.layoutIfNeeded()
        fenetres[ObjectIdentifier(scene)] = fenetre
    }

    func lever(de scene: UIWindowScene) {
        guard let fenetre = fenetres.removeValue(forKey: ObjectIdentifier(scene)) else { return }
        // Une feuille a pu se fermer entre-temps : son champ n'est plus à l'écran.
        if champ?.window != nil { champ?.becomeFirstResponder() }
        champ = nil
        fenetre.isUserInteractionEnabled = false
        UIView.animate(withDuration: 0.2) { fenetre.alpha = 0 } completion: { _ in fenetre.isHidden = true }
    }
}

private extension UIView {
    /// Un champ de l'app. L'éditeur web n'en est pas un : lui seul sait où était son curseur.
    var champEnCours: UIView? {
        if isFirstResponder { return self is UITextField || self is UITextView ? self : nil }
        return subviews.lazy.compactMap { $0.champEnCours }.first
    }
}
