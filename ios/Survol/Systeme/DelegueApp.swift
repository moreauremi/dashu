import SurvolKit
import UIKit
import UserNotifications

/// Ce que SwiftUI ne donne pas encore : l'appui long sur l'icône et le toucher d'un rappel.
final class DelegueApp: NSObject, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        // Avant la fin du lancement, sinon le toucher qui a ouvert l'app se perd.
        UNUserNotificationCenter.current().delegate = self
        // Le logo du rideau, lu d'avance. Pas plus tôt : une image lue avant le lancement fige la couleur d'accent sur celle du
        // système.
        _ = UIImage(named: "logo")
        return true
    }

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

extension DelegueApp: UNUserNotificationCenterDelegate {
    /// App ouverte : le rappel s'affiche quand même.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([.banner, .list, .sound])
    }

    /// Un rappel touché ouvre son onglet.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let demande = response.notification.request
        let jour = (demande.content.userInfo["jour"] as? String).flatMap { Jour($0) }
        let morceaux = demande.identifier.split(separator: "|")
        let tache = morceaux.first == "tache" ? morceaux.last.flatMap { Int($0) } : nil
        let sorte = Rappel.Sorte(rawValue: demande.content.threadIdentifier)
        Task { @MainActor in
            switch sorte {
            case .cours: Demandes.partagees.agenda(jour)
            case .tache: Demandes.partagees.taches(tache)
            case .minuteur: Demandes.partagees.action = .minuteur
            case nil: break
            }
        }
        completionHandler()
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
