import XCTest

/// La messagerie, sur les données d'essai : la liste, une conversation, un envoi, la nouvelle conversation.
@MainActor
final class MessagesUITests: XCTestCase {
    override func setUp() async throws { continueAfterFailure = false }

    func testListeConversationEtEnvoi() {
        let app = XCUIApplication.essai()
        app.ouvrir("Plus", "ecran-plus")
        let ligne = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Messages'")).firstMatch
        for _ in 0..<3 where !ligne.isHittable { app.swipeUp() }
        ligne.tap()
        XCTAssertTrue(app.buttons["Nouvelle conversation"].waitForExistence(timeout: 10))
        garder("\(theme)-Messages", fond: false)

        toucher(app, commence("Hugo Lambert", app))
        let champ = app.descendants(matching: .any).matching(NSPredicate(format: "placeholderValue == 'Ton message'")).firstMatch
        XCTAssertTrue(champ.waitForExistence(timeout: 10))
        champ.tap()
        champ.typeText("Super")
        app.buttons["Envoyer"].tap()
        let envoye = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Toi' AND label CONTAINS 'Super'")).firstMatch
        XCTAssertTrue(envoye.waitForExistence(timeout: 10), "le message envoyé n'est pas dans le fil")
        garder("\(theme)-Conversation", fond: false)
        envoye.press(forDuration: 1)
        XCTAssertTrue(app.buttons["Répondre"].waitForExistence(timeout: 5))
        garder("\(theme)-Message-Menu", fond: false)
    }

    /// iOS 27 : glisser un message vers la droite y répond ; l'appui long garde son menu.
    func testGlisserPourRepondre() throws {
        guard #available(iOS 27.0, *) else { throw XCTSkip("Le geste est propre à iOS 27 : en dessous, le menu seul.") }
        let app = XCUIApplication.essai()
        app.ouvrir("Plus", "ecran-plus")
        let ligne = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Messages'")).firstMatch
        for _ in 0..<3 where !ligne.isHittable { app.swipeUp() }
        ligne.tap()
        XCTAssertTrue(app.buttons["Nouvelle conversation"].waitForExistence(timeout: 10))
        toucher(app, commence("Hugo Lambert", app))
        let messages = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Hugo Lambert,'"))
        XCTAssertTrue(messages.firstMatch.waitForExistence(timeout: 10))
        Thread.sleep(forTimeInterval: 1)
        let message = try XCTUnwrap(messages.allElementsBoundByIndex.last { $0.isHittable })
        // Un glisser court découvre le bouton ; un long répond tout de suite.
        let prise = message.coordinate(withNormalizedOffset: CGVector(dx: 0.2, dy: 0.5))
        prise.press(forDuration: 0.1, thenDragTo: prise.withOffset(CGVector(dx: 130, dy: 0)))
        let repondre = app.buttons["Répondre"].firstMatch
        XCTAssertTrue(repondre.waitForExistence(timeout: 5), "glisser ne découvre pas « Répondre »")
        garder("\(theme)-Message-Glisser", fond: false)
        repondre.tap()
        let citation = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Réponse à Hugo Lambert'")).firstMatch
        XCTAssertTrue(citation.waitForExistence(timeout: 5), "le bouton découvert n'ouvre pas la réponse")
        garder("\(theme)-Message-Glisse", fond: false)
        app.buttons["Annuler"].firstMatch.tap()
        XCTAssertTrue(citation.waitForNonExistence(timeout: 3))
        // Le clavier a poussé le premier message hors de l'écran.
        let visible = messages.allElementsBoundByIndex.last { $0.isHittable }
        visible?.press(forDuration: 1)
        XCTAssertTrue(app.buttons["Répondre"].waitForExistence(timeout: 5), "le menu de l'appui long a disparu")
    }

    func testRetirerLAccord() {
        let app = XCUIApplication.essai()
        app.ouvrir("Plus", "ecran-plus")
        toucher(app, commence("Réglages", app))
        toucher(app, app.buttons["Compte"].firstMatch)
        XCTAssertTrue(app.navigationBars["Compte"].waitForExistence(timeout: 10))
        toucher(app, app.buttons["Retirer mon accord"].firstMatch)
        XCTAssertTrue(app.staticTexts["Texte d'essai du retrait."].waitForExistence(timeout: 5))
        garder("\(theme)-Accord-Retirer", fond: false)
        // Deux boutons portent ce nom : celui de la confirmation est juste sous son texte.
        let bas = app.staticTexts["Texte d'essai du retrait."].frame.maxY
        app.buttons.matching(identifier: "Retirer mon accord").allElementsBoundByIndex
            .filter { $0.frame.minY >= bas }.min { $0.frame.minY < $1.frame.minY }?.tap()
        XCTAssertTrue(app.buttons["Retirer mon accord"].firstMatch.waitForNonExistence(timeout: 5), "l'accord se propose encore")
        garder("\(theme)-Accord-Retiré", fond: false)
    }

    /// Refuser garde l'écran, sans le bouton du refus ; accepter ouvre tout.
    func testRefuserPuisAccepter() {
        let app = messages(["-essai-sans-accord"])
        XCTAssertTrue(app.descendants(matching: .any)["ecran-accord-messages"].firstMatch.waitForExistence(timeout: 10))
        garder("\(theme)-Accord", fond: false)
        let refus = app.buttons["Ne pas ouvrir Messages"].firstMatch
        for _ in 0..<8 where !(refus.exists && refus.isHittable && refus.frame.maxY < app.frame.height - 60) { app.swipeUp(velocity: .slow) }
        garder("\(theme)-Accord-Boutons", fond: false)
        refus.tap()
        XCTAssertTrue(refus.waitForNonExistence(timeout: 5), "le refus se propose encore")
        garder("\(theme)-Accord-Refusé", fond: false)
        toucher(app, app.buttons["J'accepte dès maintenant"].firstMatch)
        XCTAssertTrue(app.buttons["Nouvelle conversation"].waitForExistence(timeout: 5), "la messagerie ne s'ouvre pas")
        garder("\(theme)-Accord-Accepté", fond: false)
        // La question, laissée sans réponse, se pose une fois dans la liste ; répondue, elle ne revient pas.
        let non = app.buttons["Non, d'essai"].firstMatch
        XCTAssertTrue(non.waitForExistence(timeout: 5))
        non.tap()
        XCTAssertTrue(non.waitForNonExistence(timeout: 5), "la question reste là")
        app.swipeDown()
        XCTAssertFalse(non.waitForExistence(timeout: 3), "la question revient")
        toucher(app, commence("Hugo Lambert", app))
        XCTAssertTrue(app.navigationBars["Hugo Lambert"].waitForExistence(timeout: 5))
    }

    func testBloquer() {
        let app = messages([])
        toucher(app, commence("Hugo Lambert", app))
        XCTAssertTrue(app.navigationBars["Hugo Lambert"].waitForExistence(timeout: 5))
        app.navigationBars["Hugo Lambert"].buttons.allElementsBoundByIndex.last?.tap()
        toucher(app, app.buttons["Bloquer Hugo Lambert"].firstMatch)
        XCTAssertTrue(app.navigationBars["Bloquer Hugo Lambert ?"].waitForExistence(timeout: 5))
        Thread.sleep(forTimeInterval: 1)
        garder("\(theme)-Bloquer", fond: false)
        toucher(app, app.buttons["Bloquer"].firstMatch)
        XCTAssertTrue(app.navigationBars["Bloquer Hugo Lambert ?"].waitForNonExistence(timeout: 5))
        Thread.sleep(forTimeInterval: 1)
        garder("\(theme)-Bloqué", fond: false)
    }

    /// Accepter une demande ouvre la conversation ; en envoyer une, par le nom exact, la montre dans la liste.
    func testLesDemandes() {
        let app = messages([])
        let accepter = app.buttons["Accepter la demande de Karim Benali"].firstMatch
        XCTAssertTrue(accepter.waitForExistence(timeout: 10))
        garder("\(theme)-Demandes", fond: false)
        accepter.tap()
        XCTAssertTrue(app.navigationBars["Karim Benali"].waitForExistence(timeout: 5), "la conversation ne s'ouvre pas")
        app.boutonDuHaut("Karim Benali").tap()
        XCTAssertTrue(app.buttons["Nouvelle conversation"].waitForExistence(timeout: 5))
        XCTAssertFalse(accepter.exists, "la demande est encore là")

        app.buttons["Nouvelle conversation"].tap()
        let champ = app.descendants(matching: .any).matching(NSPredicate(format: "elementType IN {45, 49}")).firstMatch
        XCTAssertTrue(champ.waitForExistence(timeout: 5))
        champ.tap()
        champ.typeText("@sacha.morin")
        let envoyer = app.buttons["Envoyer une demande à @sacha.morin"].firstMatch
        XCTAssertTrue(envoyer.waitForExistence(timeout: 5))
        garder("\(theme)-Demande-Nouvelle", fond: false)
        envoyer.tap()
        XCTAssertTrue(app.alerts["Demande envoyée"].waitForExistence(timeout: 5))
        app.alerts.buttons["OK"].tap()
        let envoyee = app.staticTexts["@sacha.morin"].firstMatch
        for _ in 0..<4 where !envoyee.waitForExistence(timeout: 2) { app.swipeUp() }
        XCTAssertTrue(envoyee.exists)
        garder("\(theme)-Demande-Envoyée", fond: false)
    }

    private func messages(_ arguments: [String]) -> XCUIApplication {
        let app = XCUIApplication.essai(arguments)
        app.ouvrir("Plus", "ecran-plus")
        toucher(app, commence("Messages", app))
        return app
    }

    private func commence(_ debut: String, _ app: XCUIApplication) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", debut)).firstMatch
    }

    private func toucher(_ app: XCUIApplication, _ element: XCUIElement) {
        _ = element.waitForExistence(timeout: 3)
        for _ in 0..<8 where !(element.exists && element.isHittable) { app.swipeUp(velocity: .slow) }
        element.tap()
    }
}
