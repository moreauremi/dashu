import Foundation
import Security
import Testing

@testable import Survol

struct ConnexionTests {
    /// Exigence 7 : sur cet iPhone seulement, jamais synchronisé.
    @Test func attributsDuTrousseau() {
        let acces = Trousseau.valeurs("x")[kSecAttrAccessible] as? String
        #expect(acces == kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly as String)
        #expect(Trousseau.element(.renouvellement)[kSecAttrSynchronizable] as? Bool == false)
    }
}
