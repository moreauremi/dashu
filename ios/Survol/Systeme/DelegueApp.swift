import UIKit

/// Ce que SwiftUI ne donne pas encore : l'appui long sur l'icône.
final class DelegueApp: NSObject, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        configurationForConnecting connectingSceneSession: UISceneSession,
        options: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
        // L'app était fermée : l'action arrive avec la scène.
        if let raccourci = options.shortcutItem { Demandes.partagees.action = ActionSysteme(rawValue: raccourci.type) }
        let configuration = UISceneConfiguration(name: nil, sessionRole: connectingSceneSession.role)
        configuration.delegateClass = DelegueScene.self
        return configuration
    }
}

final class DelegueScene: NSObject, UIWindowSceneDelegate {
    /// L'app tournait déjà.
    func windowScene(
        _ windowScene: UIWindowScene,
        performActionFor shortcutItem: UIApplicationShortcutItem,
        completionHandler: @escaping (Bool) -> Void
    ) {
        let action = ActionSysteme(rawValue: shortcutItem.type)
        Demandes.partagees.action = action
        completionHandler(action != nil)
    }
}
