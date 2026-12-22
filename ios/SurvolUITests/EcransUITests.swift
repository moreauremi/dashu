import XCTest

/// Accueil, recherche, Fichiers, Plus et Réglages, sur les données d'essai : ils s'ouvrent, et chacun a sa capture.
@MainActor
final class EcransUITests: XCTestCase {
    override func setUp() async throws { continueAfterFailure = false }

    func testAccueilEtRecherche() {
        let app = plus()
        app.buttons["Accueil"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["Notes récentes"].waitForExistence(timeout: 10) || app.staticTexts["Aujourd’hui"].exists)
        garder("\(theme)-Accueil", fond: false)
        app.swipeUp()
        garder("\(theme)-Accueil-Bas", fond: false)
        app.terminate()

        let autre = plus()
        autre.buttons["Rechercher"].firstMatch.tap()
        let champ = autre.searchFields.firstMatch
        XCTAssertTrue(champ.waitForExistence(timeout: 5))
        garder("\(theme)-Recherche-Vide", fond: false)
        champ.typeText("vlan")
        XCTAssertTrue(autre.tache("Configurer le VLAN").waitForExistence(timeout: 10))
        garder("\(theme)-Recherche", fond: false)
    }

    func testFichiers() {
        let app = XCUIApplication.essai()
        app.ouvrir("Fichiers", "ecran-fichiers-espaces")
        garder("\(theme)-Fichiers", fond: false)
        app.cells.containing(NSPredicate(format: "label BEGINSWITH 'École'")).firstMatch.tap()
        XCTAssertTrue(app.navigationBars["École"].waitForExistence(timeout: 5))
        garder("\(theme)-Fichiers-École", fond: false)
    }

    func testPlusEtReglages() {
        let app = plus()
        garder("\(theme)-Plus", fond: false)
        app.swipeUp()
        app.buttons["Réglages"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Réglages"].waitForExistence(timeout: 5))
        garder("\(theme)-Réglages", fond: false)
        let barre = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Barre du bas'")).firstMatch
        for _ in 0..<3 where !barre.isHittable { app.swipeUp() }
        barre.tap()
        XCTAssertTrue(app.navigationBars["Barre du bas"].waitForExistence(timeout: 5))
        garder("\(theme)-Barre", fond: false)
    }

    private func plus() -> XCUIApplication {
        let app = XCUIApplication.essai()
        app.ouvrir("Plus", "ecran-plus")
        return app
    }
}
