import Foundation
import Security
import SurvolKit
import Testing

@testable import Survol

struct ConnexionTests {
    private let demande = DemandeConnexion(verificateur: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk", etat: "abc")

    /// Le vecteur de la RFC 7636, annexe B.
    @Test func defiDeLaRFC() {
        #expect(demande.defi == "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM")
    }

    @Test func chaqueDemandeEstNeuve() {
        let (a, b) = (DemandeConnexion(), DemandeConnexion())
        #expect(a.verificateur != b.verificateur && a.etat != b.etat)
        #expect(a.verificateur.count == 43)
    }

    @Test func leBonRetourDonneLeCode() throws {
        let retour = try #require(URL(string: "dev.survol.app:/retour?code=XYZ&etat=abc"))
        #expect(try demande.code(dans: retour) == "XYZ")
    }

    @Test(arguments: [
        "dev.survol.app:/retour?code=XYZ&etat=autre",
        "dev.survol.app:/retour?code=XYZ",
        "dev.survol.app:/retour?etat=abc",
        "dev.survol.app:/retour?code=&etat=abc",
        "dev.survol.app:/retour?code=X&code=Y&etat=abc",
        "dev.survol.app:/retour?code=X&etat=abc&etat=abc",
        "dev.survol.app:/ailleurs?code=X&etat=abc",
        "https://survol.dev/retour?code=X&etat=abc",
    ])
    func unAutreRetourEstRefuse(_ adresse: String) throws {
        let retour = try #require(URL(string: adresse))
        #expect(throws: DemandeConnexion.RetourRefuse.self) { try demande.code(dans: retour) }
    }

    /// Exigence 7 : sur cet iPhone seulement, jamais synchronisé.
    @Test func attributsDuTrousseau() {
        let acces = Trousseau.valeurs("x")[kSecAttrAccessible] as? String
        #expect(acces == kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly as String)
        #expect(Trousseau.element(.renouvellement)[kSecAttrSynchronizable] as? Bool == false)
    }
}
