import XCTest

/// Parcourt les onglets en clair, en sombre et en très grand texte, et garde une
/// capture de chacun : la CI les publie (branche `captures-ios`).
@MainActor
final class CapturesUITests: XCTestCase {
    private let onglets = ["Accueil", "Tâches", "Notes", "Agenda"]

    func testClair() { parcourir("clair", []) }

    func testSombre() { parcourir("sombre", ["-AppleInterfaceStyle", "Dark"]) }

    func testTresGrandTexte() {
        parcourir("grand-texte", ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXL"])
    }

    private func parcourir(_ mode: String, _ arguments: [String]) {
        let app = XCUIApplication()
        app.launchArguments = ["-essai"] + arguments
        app.launch()

        for nom in onglets {
            let onglet = app.tabBars.buttons[nom]
            XCTAssertTrue(onglet.waitForExistence(timeout: 30), "l'onglet « \(nom) » manque")
            onglet.tap()
            XCTAssertTrue(app.navigationBars[nom].waitForExistence(timeout: 10), "l'écran « \(nom) » ne s'affiche pas")

            let capture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
            capture.name = "\(mode)-\(nom)"
            capture.lifetime = .keepAlways
            add(capture)
        }
    }
}
