import XCTest

/// Les notes, sans serveur : la liste, la lecture, le menu « … », la recherche.
@MainActor
final class NotesUITests: XCTestCase {
    override func setUp() async throws { continueAfterFailure = false }

    func testListeEtNotes() {
        let app = notes()
        garder("\(theme)-Notes", fond: false)
        lire(app, "Cours réseau")
        garder("\(theme)-Note", fond: false)
        app.swipeUp()
        garder("\(theme)-Note-Bas", fond: false)
        revenir(app)
        // Dans l'ordre de la liste : `lire` ne la fait défiler que vers le bas.
        lire(app, "Sans titre")
        garder("\(theme)-Note-Sans-Titre", fond: false)
        revenir(app)
        lire(app, "Idées pour le projet")
        XCTAssertTrue(app.staticTexts["Pistes"].waitForExistence(timeout: 8), "le texte de la note n'arrive pas")
        garder("\(theme)-Note-Titre-Long", fond: false)
    }

    func testNoteVide() {
        let app = notes()
        app.buttons["Nouvelle note"].firstMatch.tap()
        // La page est prête à écrire : on tape sans rien toucher d'abord, et Entrée mène au texte.
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "le clavier n'est pas prêt")
        garder("\(theme)-Note-Nouvelle", fond: false)
        app.typeText("Note rapide\nSon texte")
        app.buttons["OK"].tap()
        XCTAssertTrue(app.buttons["Actions de la note"].waitForExistence(timeout: 5))
        garder("\(theme)-Note-Vide", fond: false)
    }

    /// Sans réseau, la note écrite reste dans la liste, et se rouvre avec son texte.
    func testUneNoteSansReseau() {
        let app = XCUIApplication.essai(["-essai-hors-ligne"])
        app.ouvrir("Notes", "ecran-notes")
        XCTAssertTrue(app.buttons["Nouvelle note"].firstMatch.waitForExistence(timeout: 10))
        Thread.sleep(forTimeInterval: 11)
        app.buttons["Nouvelle note"].firstMatch.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "le clavier n'est pas prêt")
        app.typeText("Note du train\nÉcrite sans réseau")
        app.buttons["OK"].tap()
        let gardee = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Note du train'")).firstMatch
        if !gardee.waitForExistence(timeout: 5) { app.boutonDuHaut().tap() }
        XCTAssertTrue(gardee.waitForExistence(timeout: 5), "la note n'est pas dans la liste")
        garder("\(theme)-Note-Gardée", fond: false)
        gardee.tap()
        let texte = app.descendants(matching: .any).matching(NSPredicate(format: "value CONTAINS 'Écrite sans réseau'")).firstMatch
        XCTAssertTrue(texte.waitForExistence(timeout: 5), "la note se rouvre sans son texte")
    }

    func testMenuEtRecherche() {
        let app = notes()
        lire(app, "Cours réseau")
        app.buttons["Actions de la note"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Partager le texte"].waitForExistence(timeout: 5))
        garder("\(theme)-Note-Menu", fond: false)
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.8)).tap()
        revenir(app)
        let champ = app.searchFields.firstMatch
        if !champ.exists { app.buttons["Rechercher"].firstMatch.tap() }
        XCTAssertTrue(champ.waitForExistence(timeout: 5))
        champ.tap()
        champ.typeText("VLAN")
        XCTAssertTrue(ligne(app, "Cours réseau").waitForExistence(timeout: 5))
        XCTAssertTrue(ligne(app, "Compte rendu").waitForNonExistence(timeout: 5), "la recherche ne trie rien")
        garder("\(theme)-Notes-Recherche", fond: false)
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
        app.boutonDuHaut().tap()
        XCTAssertTrue(app.navigationBars["Notes"].waitForExistence(timeout: 5))
    }
}
