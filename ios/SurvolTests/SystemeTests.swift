import Foundation
import Testing

@testable import Survol

struct SystemeTests {
    /// Un type mal écrit dans `Info.plist` donnerait un raccourci qui ne fait rien.
    @Test func chaqueRaccourciDeLIconeAUneAction() throws {
        let raccourcis = try #require(Bundle.main.object(forInfoDictionaryKey: "UIApplicationShortcutItems") as? [[String: Any]])
        let actions = raccourcis.compactMap { ($0["UIApplicationShortcutItemType"] as? String).flatMap(ActionSysteme.init(rawValue:)) }
        #expect(actions == [.nouvelleTache, .nouvelleNote, .prochainCours])
    }
}
