import XCTest

/// Les notes, sans serveur : la liste, la lecture, le menu « … », la recherche.
@MainActor
final class NotesUITests: XCTestCase {
    private let theme = ProcessInfo.processInfo.environment["THEME"] ?? "clair"

    override func setUp() async throws { continueAfterFailure = false }

    func testListeEtNotes() {
        let app = notes()
        garder("Notes")
        lire(app, "Cours réseau")
        garder("Note")
        app.swipeUp()
        garder("Note-Bas")
        revenir(app)
        lire(app, "Idées pour le projet")
        XCTAssertTrue(app.staticTexts["Pistes"].waitForExistence(timeout: 8), "le texte de la note n'arrive pas")
        garder("Note-Titre-Long")
        revenir(app)
        lire(app, "Sans titre")
        garder("Note-Sans-Titre")
    }

    func testNoteVide() {
        let app = notes()
        app.buttons["Nouvelle note"].firstMatch.tap()
        let champ = app.alerts.textFields.firstMatch
        XCTAssertTrue(champ.waitForExistence(timeout: 5))
        champ.typeText("Note vide")
        app.alerts.buttons["Créer"].tap()
        XCTAssertTrue(app.buttons["Actions de la note"].waitForExistence(timeout: 5))
        garder("Note-Vide")
    }

    func testMenuEtRecherche() {
        let app = notes()
        lire(app, "Cours réseau")
        app.buttons["Actions de la note"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Partager le texte"].waitForExistence(timeout: 5))
        garder("Note-Menu")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.8)).tap()
        revenir(app)
        let champ = app.searchFields.firstMatch
        if !champ.exists { app.buttons["Rechercher"].firstMatch.tap() }
        XCTAssertTrue(champ.waitForExistence(timeout: 5))
        champ.tap()
        champ.typeText("VLAN")
        XCTAssertTrue(ligne(app, "Cours réseau").waitForExistence(timeout: 5))
        XCTAssertTrue(ligne(app, "Compte rendu").waitForNonExistence(timeout: 5), "la recherche ne trie rien")
        garder("Notes-Recherche")
    }

    private func notes() -> XCUIApplication {
        let app = XCUIApplication.essai()
        app.ouvrir("Notes", "ecran-notes")
        XCTAssertTrue(ligne(app, "Cours réseau").waitForExistence(timeout: 10))
        return app
    }

    private func ligne(_ app: XCUIApplication, _ debut: String) -> XCUIElement {
        app.cells.containing(NSPredicate(format: "label BEGINSWITH %@", debut)).firstMatch
    }

    private func lire(_ app: XCUIApplication, _ debut: String) {
        let note = ligne(app, debut)
        for _ in 0..<3 where !note.isHittable { app.swipeUp() }
        note.tap()
        XCTAssertTrue(app.buttons["Modifier"].waitForExistence(timeout: 5), "la note « \(debut) » ne s'ouvre pas")
    }

    private func revenir(_ app: XCUIApplication) {
        app.navigationBars.buttons.firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Notes"].waitForExistence(timeout: 5))
    }

    private func garder(_ nom: String) {
        Thread.sleep(forTimeInterval: 1)
        let capture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        capture.name = "\(theme)-\(nom)"
        capture.lifetime = .keepAlways
        add(capture)
    }
}
