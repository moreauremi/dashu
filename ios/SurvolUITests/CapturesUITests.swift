import XCTest

/// Parcourt les onglets en clair, en sombre et en très grand texte, et garde une
/// capture de chacun : la CI les publie (branche `captures-ios`).
@MainActor
final class CapturesUITests: XCTestCase {
    /// (nom de l'onglet, identifiant d'accessibilité de son écran : `ecran-…`). La barre suit `mobile_tabs` des
    /// données d'essai (`settings.json` : Tâches, Agenda, Notes, Fichiers), puis « Plus » ; Accueil est dans Plus.
    private let onglets = [
        ("Tâches", "ecran-taches"), ("Agenda", "ecran-agenda"), ("Notes", "ecran-notes"),
        ("Fichiers", "ecran-fichiers"), ("Plus", "ecran-plus"),
    ]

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
