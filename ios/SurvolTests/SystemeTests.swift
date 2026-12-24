import AppIntents
import Foundation
import Testing
import UIKit

@testable import Survol

struct SystemeTests {
    /// Un type mal écrit dans `Info.plist` donnerait un raccourci qui ne fait rien.
    @Test func chaqueRaccourciDeLIconeAUneAction() throws {
        let raccourcis = try #require(Bundle.main.object(forInfoDictionaryKey: "UIApplicationShortcutItems") as? [[String: Any]])
        let actions = raccourcis.compactMap { ($0["UIApplicationShortcutItemType"] as? String).flatMap(ActionSysteme.init(rawValue:)) }
        #expect(actions == [.nouvelleTache, .nouvelleNote, .prochainCours])
    }

    /// Lire ne relance jamais une lecture : sinon les rappels se recalculeraient en boucle.
    @Test func seulesLesEcrituresDeTachesEtDAgendaComptent() throws {
        func change(_ methode: String, _ chemin: String) throws -> Bool {
            var requete = URLRequest(url: try #require(URL(string: "https://essai.invalid\(chemin)")))
            requete.httpMethod = methode
            return TransportTemoin.change(requete)
        }
        #expect(try change("PATCH", "/api/app/v1/tasks/3"))
        #expect(try change("DELETE", "/api/app/v1/events/3"))
        #expect(try change("POST", "/api/app/v1/calendar/refresh"))
        #expect(try change("POST", "/api/app/v1/minuteur/start"))
        #expect(try !change("GET", "/api/app/v1/tasks"))
        #expect(try !change("GET", "/api/app/v1/minuteur"))
        #expect(try !change("POST", "/api/app/v1/notes"))
        #expect(try !change("POST", "/app/jeton"))
    }

    /// Le widget n'a pas le jeton : une coche se fait dans l'app, iPhone déverrouillé.
    @available(iOS 27.0, *)
    @Test func uneCocheDuWidgetSeFaitDansLApp() {
        #expect(CocherUneTache.allowedExecutionTargets == .main)
        #expect(CocherUneTache.authenticationPolicy == .requiresLocalDeviceAuthentication)
        #expect(!CocherUneTache.isDiscoverable)
    }

    /// Lire une image avant la fin du lancement rendait tous les boutons au bleu d'iOS.
    @Test @MainActor func laCouleurDAccentEstCelleDeSurvol() throws {
        let teinte = UIColor.tintColor
        let clair = UITraitCollection(userInterfaceStyle: .light)
        let voulue = try #require(UIColor(named: "AccentColor")).resolvedColor(with: clair)
        #expect(teinte.resolvedColor(with: clair).cgColor.components == voulue.cgColor.components)
    }
}
