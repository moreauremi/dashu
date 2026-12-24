import Testing
import UIKit

@testable import Survol

@MainActor
struct RideauTests {
    /// Au-dessus des feuilles et des alertes, dès que la scène n'est plus active ; parti au retour.
    @Test func seBaisseEtSeLeve() async throws {
        let scene = try #require(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let rideau = Rideau()
        NotificationCenter.default.post(name: UIScene.willDeactivateNotification, object: scene)
        let fenetre = try #require(rideau.fenetre(de: scene))
        #expect(!fenetre.isHidden && fenetre.windowLevel > .alert)
        NotificationCenter.default.post(name: UIScene.didActivateNotification, object: scene)
        #expect(rideau.fenetre(de: scene) == nil)
        #expect(!fenetre.isUserInteractionEnabled, "le fondu ne retient pas le doigt")
        for _ in 0..<100 where !fenetre.isHidden { try await Task.sleep(for: .milliseconds(20)) }
        #expect(fenetre.isHidden)
    }
}
