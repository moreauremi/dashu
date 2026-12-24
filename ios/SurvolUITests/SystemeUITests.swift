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
        // Allumé sur une installation neuve : on repart d'éteint.
        let echeance = app.switches["À l’échéance d’une tâche"]
        if echeance.value as? String == "1" { echeance.switches.firstMatch.tap() }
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
        try XCTSkipIf(app.frame.width > app.frame.height * 0.6, "iPhone Duo replié : l'essai ne sait pas y rejoindre l'écran d'accueil")
        XCTAssertTrue(app.tache("Configurer le VLAN").waitForExistence(timeout: 10))
        // Une seconde de pause, puis la lecture de l'agenda, des tâches et des espaces.
        Thread.sleep(forTimeInterval: 4)
        XCUIDevice.shared.press(.home)
        Thread.sleep(forTimeInterval: 1)
        garder("\(theme)-Icône", fond: false)
        for page in 0..<4 { poser(page) }
    }

    /// Un vrai widget touché, l'app déjà lancée sur une note ouverte : l'agenda s'ouvre, une feuille se ferme d'abord.
    func testToucherLeWidget() throws {
        try XCTSkipUnless(Locale.preferredLanguages.first?.hasPrefix("fr") == true, "simulateur pas en français")
        let app = XCUIApplication.essai()
        try XCTSkipIf(app.frame.width > app.frame.height * 0.6, "iPhone Duo replié : l'essai ne sait pas y rejoindre l'écran d'accueil")
        app.ouvrir("Notes", "ecran-notes")
        app.cells.containing(NSPredicate(format: "label BEGINSWITH 'Cours réseau'")).firstMatch.tap()
        XCTAssertTrue(app.buttons["Modifier"].waitForExistence(timeout: 10))
        Thread.sleep(forTimeInterval: 3)
        XCUIDevice.shared.press(.home)
        Thread.sleep(forTimeInterval: 1)
        poser(0)
        print("ACCUEIL", accueil.debugDescription)
        toucherLeWidget()
        XCTAssertTrue(app.buttons["Aujourd’hui"].waitForExistence(timeout: 10), "l'agenda ne s'ouvre pas")
        garder("\(theme)-Widget-Touche", fond: false)

        app.ouvrir("Tâches", "ecran-taches")
        app.buttons["Nouvelle tâche"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Nouvelle tâche"].waitForExistence(timeout: 5))
        XCUIDevice.shared.press(.home)
        Thread.sleep(forTimeInterval: 1)
        toucherLeWidget()
        XCTAssertTrue(app.buttons["Aujourd’hui"].waitForExistence(timeout: 10), "la feuille reste devant")
        // La feuille se rouvre : l'écran sait qu'elle a été fermée.
        app.ouvrir("Tâches", "ecran-taches")
        app.buttons["Nouvelle tâche"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Nouvelle tâche"].waitForExistence(timeout: 5))
    }

    private func toucherLeWidget() {
        accueil.coordinate(withNormalizedOffset: CGVector(dx: 0.27, dy: 0.17)).tap()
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
