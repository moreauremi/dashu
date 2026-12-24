import XCTest

/// Les retours de Rémi sur son iPhone : l'éditeur, le menu des espaces, la loupe et la recherche sur place.
@MainActor
final class RetoursUITests: XCTestCase {
    override func setUp() async throws { continueAfterFailure = false }
    override func tearDown() async throws { XCUIDevice.shared.orientation = .portrait }

    /// Le titre et la première ligne se voient dès « Modifier », sous la barre du haut et sous le bandeau.
    func testLEditeurCommenceSousLaBarre() {
        // Petit texte : sous 16 px, iOS zoomerait sur la page au premier toucher.
        let petit = ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryS"]
        for (coupure, arguments) in [(false, petit), (true, ["-essai-coupure"]), (true, ["-essai-coupure", "-essai-ancienne-page"])] {
            let app = XCUIApplication.essai(arguments)
            app.ouvrir("Notes", "ecran-notes")
            app.cells.containing(NSPredicate(format: "label BEGINSWITH 'Cours réseau'")).firstMatch.tap()
            XCTAssertTrue(app.buttons["Modifier"].waitForExistence(timeout: 10))
            app.buttons["Modifier"].tap()
            XCTAssertTrue(app.buttons["OK"].waitForExistence(timeout: 20))
            Thread.sleep(forTimeInterval: 2)
            let nom = coupure ? "Editeur-Bandeau" : "Editeur"
            garder("\(theme)-\(nom)", fond: false)
            verifierLeHaut(app, coupure, nom)
            guard !coupure else { continue }

            app.webViews.firstMatch.swipeUp()
            garder("\(theme)-Editeur-Defile", fond: false)
            app.buttons["OK"].tap()
            for _ in 0..<4 { app.webViews.firstMatch.swipeDown() }
            Thread.sleep(forTimeInterval: 1)
            verifierLeHaut(app, false, "sans clavier")
            XCUIDevice.shared.orientation = .landscapeLeft
            Thread.sleep(forTimeInterval: 2)
            for _ in 0..<2 { app.webViews.firstMatch.swipeDown() }
            Thread.sleep(forTimeInterval: 1)
            garder("\(theme)-Editeur-Couche", fond: false)
            verifierLeHaut(app, false, "couché")
            XCUIDevice.shared.orientation = .portrait
            Thread.sleep(forTimeInterval: 1)
        }
    }

    /// Un lien refusé se dit, une autre note s'ouvre dans l'app, une page dans Safari, même par `window.open`. Et rien ne zoome.
    func testLesLiensDeLEditeur() {
        let app = XCUIApplication.essai()
        app.ouvrir("Notes", "ecran-notes")
        app.cells.containing(NSPredicate(format: "label BEGINSWITH 'Cours réseau'")).firstMatch.tap()
        XCTAssertTrue(app.buttons["Modifier"].waitForExistence(timeout: 10))
        app.buttons["Modifier"].tap()
        XCTAssertTrue(app.buttons["OK"].waitForExistence(timeout: 20))
        app.buttons["OK"].tap()
        XCTAssertTrue(app.buttons["Modifier"].waitForExistence(timeout: 10))
        let web = app.webViews.firstMatch
        let largeur = web.textFields["Titre de la note"].frame.width
        web.pinch(withScale: 2, velocity: 2)
        Thread.sleep(forTimeInterval: 1)
        XCTAssertEqual(web.textFields["Titre de la note"].frame.width, largeur, accuracy: 1, "la note a zoomé")

        web.links["Lien refusé"].tap()
        XCTAssertTrue(app.alerts["Ce lien ne s’ouvre pas depuis une note."].waitForExistence(timeout: 5))
        app.alerts.buttons["OK"].tap()

        let safari = XCUIApplication(bundleIdentifier: "com.apple.mobilesafari")
        web.buttons["Ouvrir le lien"].tap()
        XCTAssertTrue(safari.wait(for: .runningForeground, timeout: 15), "window.open ne mène pas à Safari")
        app.activate()
        // Au retour, l'app est encore un instant sous son logo, qui prendrait le toucher.
        Thread.sleep(forTimeInterval: 2)

        web.links["Lien vers une note"].tap()
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Compte rendu'")).firstMatch.waitForExistence(timeout: 10))
        app.boutonDuHaut().tap()
        XCTAssertTrue(app.navigationBars["Notes"].waitForExistence(timeout: 5))
    }

    /// Dix fois de suite : le clavier est là, et le titre à sa place. Le défaut d'avant ne se voyait qu'une fois sur quatre.
    func testDixOuvertures() {
        let app = XCUIApplication.essai()
        app.ouvrir("Notes", "ecran-notes")
        for fois in 1...10 {
            app.cells.containing(NSPredicate(format: "label BEGINSWITH 'Cours réseau'")).firstMatch.tap()
            XCTAssertTrue(app.buttons["Modifier"].waitForExistence(timeout: 10))
            app.buttons["Modifier"].tap()
            XCTAssertTrue(app.buttons["OK"].waitForExistence(timeout: 20))
            XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "pas de clavier, ouverture \(fois)")
            Thread.sleep(forTimeInterval: 1)
            verifierLeHaut(app, false, "ouverture \(fois)")
            app.buttons["OK"].tap()
            XCTAssertTrue(app.buttons["Modifier"].waitForExistence(timeout: 10))
            app.boutonDuHaut().tap()
        }
    }

    private func verifierLeHaut(_ app: XCUIApplication, _ bandeau: Bool, _ quand: String) {
        let titre = app.webViews.textFields["Titre de la note"].firstMatch
        XCTAssertTrue(titre.waitForExistence(timeout: 5))
        var barre = app.navigationBars.firstMatch.frame.maxY
        if bandeau {
            let texte = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Hors connexion'")).firstMatch
            XCTAssertTrue(texte.waitForExistence(timeout: 5))
            barre = max(barre, texte.frame.maxY)
        }
        print("HAUT", quand, titre.frame, barre)
        XCTAssertGreaterThanOrEqual(titre.frame.minY, barre - 1, "le titre est sous la barre (\(quand))")
        if app.frame.width < app.frame.height {
            XCTAssertEqual(titre.frame.minX, 16, accuracy: 0.5, "la page a zoomé ou glissé (\(quand))")
            // Replié, le Duo a ses onglets à droite : la page y est moins large.
            if app.frame.width < app.frame.height * 0.6 { XCTAssertEqual(titre.frame.maxX, app.frame.width - 16, accuracy: 0.5, "la page a zoomé (\(quand))") }
        }
        XCTAssertLessThan(titre.frame.minY, barre + 40, "le titre est trop bas (\(quand))")
    }

    /// Un menu, pas une feuille ; « Gérer les espaces » ouvre l'écran.
    func testMenuDesEspaces() {
        let app = XCUIApplication.essai()
        app.ouvrir("Tâches", "ecran-taches")
        let pastille = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Espace :'")).firstMatch
        pastille.tap()
        XCTAssertTrue(app.buttons["École"].waitForExistence(timeout: 5))
        Thread.sleep(forTimeInterval: 1)
        garder("\(theme)-Menu-Espaces", fond: false)
        app.buttons["École"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Espace : École"].waitForExistence(timeout: 5))
        app.buttons["Espace : École"].firstMatch.tap()
        app.buttons["Gérer les espaces"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["Espace actif"].waitForExistence(timeout: 5))
        garder("\(theme)-Gerer-Espaces", fond: false)
    }

    /// Au même endroit partout où il y a une recherche, en haut à gauche.
    func testLaLoupeEstAuMemeEndroit() {
        let app = XCUIApplication.essai(["-essai-barre", "dashboard,notes,tasks,calendar"])
        var places: [CGRect] = []
        app.ouvrir("Notes", "ecran-notes")
        places.append(loupe(app, "Notes"))
        app.ouvrir("Plus", "ecran-plus")
        places.append(loupe(app, "Plus"))
        app.ouvrir("Accueil", "ecran-accueil")
        places.append(loupe(app, "Accueil"))
        XCTAssertEqual(places[1], places[2])
        XCTAssertEqual(places[0], places[1])
        // Replié, le Duo la range en haut à droite, partout pareil : le système décide.
        if app.frame.width < app.frame.height * 0.6 { XCTAssertLessThan(places[0].midX, app.frame.midX, "à gauche") }
    }

    private func loupe(_ app: XCUIApplication, _ nom: String) -> CGRect {
        let loupes = app.buttons.matching(NSPredicate(format: "label == 'Rechercher'"))
        XCTAssertTrue(loupes.firstMatch.waitForExistence(timeout: 5), "pas de loupe dans \(nom)")
        Thread.sleep(forTimeInterval: 1)
        garder("\(theme)-Loupe-\(nom)", fond: false)
        print("LOUPE", nom, loupes.allElementsBoundByIndex.map(\.frame))
        XCTAssertEqual(loupes.count, 1, "une seule loupe dans \(nom)")
        return loupes.firstMatch.frame
    }

    /// Champ vide : l'écran reste. Les résultats le couvrent pendant la frappe ; fermer le rend à la même hauteur.
    func testLaRechercheResteSurPlace() {
        let app = XCUIApplication.essai(["-essai-barre", "dashboard,notes,tasks,calendar"])
        app.ouvrir("Accueil", "ecran-accueil")
        XCTAssertTrue(app.staticTexts["Ensuite"].waitForExistence(timeout: 10) || app.staticTexts["En ce moment"].exists)
        let repere = app.tache("Configurer le VLAN")
        XCTAssertTrue(repere.waitForExistence(timeout: 10))
        let avant = repere.frame.minY
        app.buttons.matching(NSPredicate(format: "label == 'Rechercher'")).allElementsBoundByIndex.last { $0.isHittable }?.tap()
        let champ = app.searchFields.firstMatch
        XCTAssertTrue(champ.waitForExistence(timeout: 5))
        Thread.sleep(forTimeInterval: 1)
        garder("\(theme)-Recherche-Ouverte", fond: false)
        XCTAssertTrue(repere.exists, "l'Accueil reste visible")
        champ.typeText("vlan")
        XCTAssertTrue(app.staticTexts["Notes"].firstMatch.waitForExistence(timeout: 10))
        Thread.sleep(forTimeInterval: 1)
        garder("\(theme)-Recherche-Resultats", fond: false)
        app.buttons["fermer"].firstMatch.tap()
        Thread.sleep(forTimeInterval: 2)
        garder("\(theme)-Recherche-Fermee", fond: false)
        XCTAssertFalse(champ.exists, "le champ reste après la croix")
        XCTAssertEqual(repere.frame.minY, avant, accuracy: 2)
    }
}
