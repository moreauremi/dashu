import XCTest

/// Parcourt les onglets en clair, en sombre et en très grand texte, et garde une
/// capture de chacun : la CI les publie (branche `captures-ios`).
@MainActor
final class CapturesUITests: XCTestCase {
    /// (nom de l'onglet, identifiant d'accessibilité de son écran : `ecran-…`)
    private let onglets = [("Accueil", "ecran-accueil"), ("Tâches", "ecran-taches"), ("Notes", "ecran-notes"), ("Agenda", "ecran-agenda")]

    func testClair() { parcourir("clair", []) }

    func testSombre() { parcourir("sombre", ["-AppleInterfaceStyle", "Dark"]) }

    func testTresGrandTexte() {
        parcourir("grand-texte", ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXL"])
    }

    private func parcourir(_ mode: String, _ arguments: [String]) {
        let app = XCUIApplication()
        app.launchArguments = ["-essai"] + arguments
        app.launch()

        for (nom, ecran) in onglets {
            let onglet = app.tabBars.buttons[nom]
            XCTAssertTrue(onglet.waitForExistence(timeout: 30), "l'onglet « \(nom) » manque")
            onglet.tap()
            let ecranAffiche = app.descendants(matching: .any).matching(identifier: ecran).firstMatch
            XCTAssertTrue(ecranAffiche.waitForExistence(timeout: 10), "l'écran « \(nom) » (\(ecran)) ne s'affiche pas")

            let capture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
            capture.name = "\(mode)-\(nom)"
            capture.lifetime = .keepAlways
            add(capture)
        }
    }
}
