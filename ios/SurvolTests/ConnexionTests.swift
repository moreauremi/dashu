import Foundation
import Security
import SurvolKit
import Testing

@testable import Survol

struct ConnexionTests {
    /// Exigence 7 : sur cet iPhone seulement, jamais synchronisé.
    @Test func attributsDuTrousseau() {
        let acces = Trousseau.valeurs("x")[kSecAttrAccessible] as? String
        #expect(acces == kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly as String)
        #expect(Trousseau.element(.renouvellement)[kSecAttrSynchronizable] as? Bool == false)
    }

    /// Trousseau fermé (iPhone redémarré) : ni connecté, ni déconnecté ; la vraie réponse au déverrouillage.
    @MainActor @Test(arguments: [("jeton" as String?, Session.Etat.connectee), (nil, .deconnectee)])
    func trousseauIllisiblePuisOuvert(jeton: String?, attendu: Session.Etat) throws {
        let coffre = CoffreFerme(jeton: jeton)
        let dossier = URL.temporaryDirectory.appending(path: UUID().uuidString)
        let session = Session(
            serveur: try #require(URL(string: "https://essai.invalid")),
            transport: TransportEssai(), coffre: coffre, cache: Cache(dossier: dossier)
        )
        #expect(session.etat == .illisible)
        session.relire()
        #expect(session.etat == .illisible)
        coffre.ferme = false
        session.relire()
        #expect(session.etat == attendu)
    }
}

private final class CoffreFerme: Coffre, @unchecked Sendable {
    var ferme = true
    let jeton: String?

    init(jeton: String?) { self.jeton = jeton }

    func lire(_ e: Entree) throws -> String? {
        if ferme { throw Trousseau.Erreur(code: errSecInteractionNotAllowed) }
        return e == .renouvellement ? jeton : nil
    }

    func ecrire(_ jeton: String?, _ e: Entree) throws {}
}
