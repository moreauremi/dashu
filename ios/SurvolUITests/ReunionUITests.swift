import XCTest

/// L'essai du module Réunion, dans la version de développement.
@MainActor
final class ReunionUITests: XCTestCase {
    override func setUp() async throws { continueAfterFailure = false }

    /// Posée sur une ligne de Plus, la couverture fermait cette feuille en moins d'une seconde.
    func testLaFeuillePrevenirResteOuverte() {
        let app = XCUIApplication.essai()
        app.ouvrir("Plus", "ecran-plus")
        let lien = app.buttons["Réunion (essai)"].firstMatch
        for _ in 0..<4 where !(lien.exists && lien.isHittable) { app.swipeUp() }
        lien.tap()
        let ecouter = app.buttons["Écouter"].firstMatch
        XCTAssertTrue(ecouter.waitForExistence(timeout: 5))
        garder("\(theme)-Réunion", fond: false)
        ecouter.tap()
        let feuille = app.navigationBars["Prévenir"]
        XCTAssertTrue(feuille.waitForExistence(timeout: 5))
        XCTAssertFalse(feuille.waitForNonExistence(timeout: 5), "la feuille s'est refermée toute seule")
        garder("\(theme)-Réunion-Prévenir", fond: false)
        XCTAssertFalse(app.buttons["Commencer"].isEnabled, "on peut commencer sans avoir prévenu")
        app.boutonDuHaut("Prévenir").tap()
        XCTAssertTrue(ecouter.waitForExistence(timeout: 5))
    }
}
