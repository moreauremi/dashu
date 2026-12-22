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

        app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Hugo Lambert'")).firstMatch.tap()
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
}
