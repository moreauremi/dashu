import XCTest

/// Ce que l'app pose dans l'iPhone : les rappels et leur permission, le widget, l'icône.
@MainActor
final class SystemeUITests: XCTestCase {
    override func setUp() async throws { continueAfterFailure = false }

    private let accueil = XCUIApplication(bundleIdentifier: "com.apple.springboard")

    /// La permission d'iOS ne se demande qu'au premier rappel choisi.
    func testRappels() {
        let app = XCUIApplication.essai()
        app.ouvrir("Plus", "ecran-plus")
        app.swipeUp()
        app.buttons["Réglages"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Réglages"].waitForExistence(timeout: 5))
        let ligne = app.buttons["Rappels"].firstMatch
        for _ in 0..<3 where !ligne.isHittable { app.swipeUp() }
        ligne.tap()
        XCTAssertTrue(app.navigationBars["Rappels"].waitForExistence(timeout: 5))
        XCTAssertFalse(accueil.alerts.firstMatch.exists, "la permission se demande trop tôt")
        garder("\(theme)-Rappels", fond: false)
        app.switches["À l’échéance d’une tâche"].switches.firstMatch.tap()
        // Déjà répondu sur ce simulateur : iOS ne repose pas la question.
        if accueil.alerts.firstMatch.waitForExistence(timeout: 5) {
            garder("\(theme)-Rappels-Permission", fond: false)
            accueil.alerts.buttons.element(boundBy: 1).tap()
        }
        garder("\(theme)-Rappels-Choisis", fond: false)
        XCTAssertEqual(app.switches["À l’échéance d’une tâche"].value as? String, "1")
        app.switches["À l’échéance d’une tâche"].switches.firstMatch.tap()
    }

    /// Une fois l'app ouverte, les quatre widgets montrent la journée : l'extrait passe bien par le groupe d'apps.
    /// Les boutons de l'écran d'accueil se cherchent en français : sauté ailleurs (la CI est en anglais).
    func testWidgets() throws {
        try XCTSkipUnless(Locale.preferredLanguages.first?.hasPrefix("fr") == true, "simulateur pas en français")
        let app = XCUIApplication.essai()
        app.ouvrir("Tâches", "ecran-taches")
        XCTAssertTrue(app.tache("Configurer le VLAN").waitForExistence(timeout: 10))
        // Une seconde de pause, puis la lecture de l'agenda, des tâches et des espaces.
        Thread.sleep(forTimeInterval: 4)
        XCUIDevice.shared.press(.home)
        Thread.sleep(forTimeInterval: 1)
        garder("\(theme)-Icône", fond: false)
        for page in 0..<4 { poser(page) }
    }

    private func poser(_ page: Int) {
        accueil.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.72)).press(forDuration: 2)
        accueil.buttons["Modifier"].firstMatch.tap()
        accueil.buttons["Ajouter un widget"].firstMatch.tap()
        let champ = accueil.searchFields.firstMatch
        XCTAssertTrue(champ.waitForExistence(timeout: 5))
        champ.tap()
        champ.typeText("Survol")
        accueil.cells["Survol"].firstMatch.tap()
        let ajouter = accueil.buttons.matching(NSPredicate(format: "label CONTAINS 'Ajouter le widget'")).firstMatch
        XCTAssertTrue(ajouter.waitForExistence(timeout: 5), accueil.debugDescription)
        for _ in 0..<page { accueil.swipeLeft(); Thread.sleep(forTimeInterval: 0.7) }
        garder("\(theme)-Galerie-\(page)", fond: false)
        ajouter.tap()
        Thread.sleep(forTimeInterval: 2)
        garder("\(theme)-Pose-\(page)", fond: false)
        accueil.buttons["OK"].firstMatch.tap()
        Thread.sleep(forTimeInterval: 2)
        garder("\(theme)-Widgets-\(page)", fond: false)
    }
}
