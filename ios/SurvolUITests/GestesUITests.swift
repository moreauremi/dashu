import XCTest

/// Les gestes que l'on fait tous les jours, sur les données d'essai.
@MainActor
final class GestesUITests: XCTestCase {
    override func setUp() async throws { continueAfterFailure = false }

    func testCocherNOuvrePasLaFiche() {
        let app = taches()
        let ligne = app.tache("Configurer le VLAN")
        let avant = nombres(app)
        ligne.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 24, dy: 26)).tap()
        XCTAssertTrue(ligne.waitForNonExistence(timeout: 5), "la tâche cochée reste dans « À faire »")
        XCTAssertFalse(app.navigationBars["Tâche"].exists, "la fiche s'est ouverte")
        let avis = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        avis.name = "geste-Avis"
        avis.lifetime = .keepAlways
        add(avis)
        XCTAssertEqual(nombres(app), [avant[0] - 1, avant[1], avant[2] + 1])
    }

    func testGlisserVersEnCours() { glisser(appui: 0.6) }

    /// Le menu s'est déjà ouvert : bouger le doigt le ferme et emporte la tâche.
    func testGlisserApresLeMenu() { glisser(appui: 2, "Rendre le dossier E5", vitesse: .slow) }

    private func glisser(appui: TimeInterval, _ titre: String = "Configurer le VLAN", vitesse: XCUIGestureVelocity = .default) {
        let app = taches()
        let ligne = app.tache(titre)
        let avant = nombres(app)
        ligne.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0.25)).press(
            forDuration: appui,
            thenDragTo: app.segmentedControls.buttons.element(boundBy: 1).coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)),
            withVelocity: vitesse,
            thenHoldForDuration: 1
        )
        XCTAssertTrue(ligne.waitForNonExistence(timeout: 5), "la tâche glissée reste dans « À faire »")
        XCTAssertEqual(nombres(app), [avant[0] - 1, avant[1] + 1, avant[2]])
    }

    /// Un fichier lâché sur un dossier y va, « Annuler » le rend ; l'appui long garde son menu, et le toucher ouvre le dossier.
    func testRangerUnFichierDansUnDossier() {
        let app = XCUIApplication.essai()
        app.ouvrir("Fichiers", "ecran-fichiers-espaces")
        app.cells.containing(NSPredicate(format: "label BEGINSWITH 'École'")).firstMatch.tap()
        let fichier = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'Rapport de stage v3.docx'")).firstMatch
        let dossier = app.descendants(matching: .any).matching(NSPredicate(format: "label == 'Dossier, Cours'")).firstMatch
        XCTAssertTrue(fichier.waitForExistence(timeout: 10))
        fichier.press(forDuration: 1.2)
        XCTAssertTrue(app.buttons["Déplacer…"].waitForExistence(timeout: 5), "l'appui long n'ouvre plus le menu")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.03)).tap()
        XCTAssertTrue(app.buttons["Déplacer…"].waitForNonExistence(timeout: 5))

        fichier.press(forDuration: 0.6, thenDragTo: dossier, withVelocity: .default, thenHoldForDuration: 1)
        let annuler = app.buttons["Annuler"].firstMatch
        XCTAssertTrue(annuler.waitForExistence(timeout: 4), "le fichier n'est pas rangé")
        XCTAssertFalse(fichier.exists, "le fichier rangé reste dans la liste")
        let avis = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        avis.name = "geste-Rangé"
        avis.lifetime = .keepAlways
        add(avis)
        annuler.tap()
        XCTAssertTrue(fichier.waitForExistence(timeout: 5), "« Annuler » ne rend pas le fichier")

        dossier.tap()
        XCTAssertTrue(app.navigationBars["Cours"].waitForExistence(timeout: 5), "le dossier ne s'ouvre plus")
    }

    func testLeGrandTitreSeReduit() throws {
        let app = taches()
        let barre = app.navigationBars["Tâches"]
        let avant = barre.frame.height
        try XCTSkipIf(avant < 80, "iPhone Duo replié : le titre est déjà réduit")
        app.swipeUp()
        let reduit = expectation(for: NSPredicate { _, _ in MainActor.assumeIsolated { barre.frame.height < avant - 20 } }, evaluatedWith: nil)
        wait(for: [reduit], timeout: 5)
    }

    func testAgendaAujourdhuiPuisUnJourDuMois() throws {
        let app = XCUIApplication.essai()
        app.ouvrir("Agenda", "ecran-agenda")
        let jour = Date.FormatStyle(locale: Locale(identifier: "fr_FR"), timeZone: try XCTUnwrap(TimeZone(identifier: "Europe/Paris")))
            .day().month(.wide)
        let titre = Date().formatted(jour)
        XCTAssertTrue(app.navigationBars.staticTexts[titre].waitForExistence(timeout: 5), "l'agenda ne s'ouvre pas sur le \(titre)")

        let retour = app.buttons["BackButton"].firstMatch
        try XCTSkipUnless(retour.exists, "écran large : le Mois est à côté du Jour")
        retour.tap()
        // Le 15 existe tous les mois ; le 16 si nous sommes le 15.
        let mois = String(titre.drop { $0 != " " })
        let voulu = (titre == "15" + mois ? "16" : "15") + mois
        let numero = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", " " + voulu + " ")).firstMatch
        XCTAssertTrue(numero.waitForExistence(timeout: 5))
        numero.tap()
        XCTAssertTrue(app.navigationBars.staticTexts[voulu].waitForExistence(timeout: 5), "le \(voulu) ne s'ouvre pas")
    }

    /// Toucher une heure libre ouvre le formulaire à cette heure ; annuler revient au même jour.
    func testToucherUneHeureLibre() throws {
        let app = XCUIApplication.essai()
        app.ouvrir("Agenda", "ecran-agenda")
        Thread.sleep(forTimeInterval: 1)
        // Le jour d'essai change avec la date : on cherche une hauteur sans cours.
        let pris = app.buttons.allElementsBoundByIndex.map(\.frame).filter { $0.minX < app.frame.midX && $0.maxX > app.frame.midX }
        let hauteur = app.frame.height
        let libre = stride(from: hauteur * 0.34, to: hauteur * 0.76, by: 10).first { y in !pris.contains { $0.minY - 12 < y && y < $0.maxY + 12 } }
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: try XCTUnwrap(libre, "aucune heure libre") / hauteur)).tap()
        XCTAssertTrue(app.navigationBars["Nouvel événement"].waitForExistence(timeout: 5), "le formulaire ne s'ouvre pas")
        garder("\(theme)-Heure-Touchée", fond: false)
        app.boutonDuHaut("Nouvel événement").tap()
        XCTAssertTrue(app.navigationBars["Nouvel événement"].waitForNonExistence(timeout: 5))
        garder("\(theme)-Heure-Annulée", fond: false)
    }

    /// La semaine en liste, puis la suivante. On finit sur Jour : le dernier choix est gardé pour les autres essais.
    func testSemaineEnListe() {
        let app = XCUIApplication.essai()
        app.ouvrir("Agenda", "ecran-agenda")
        app.segmentedControls.buttons["Semaine"].tap()
        let titre = app.navigationBars.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Semaine '")).firstMatch
        XCTAssertTrue(titre.waitForExistence(timeout: 5))
        garder("\(theme)-Agenda-Semaine", fond: false)
        let avant = titre.label
        app.swipeLeft()
        Thread.sleep(forTimeInterval: 1)
        XCTAssertNotEqual(titre.label, avant, "la semaine suivante ne vient pas")
        app.segmentedControls.buttons["Jour"].tap()
        XCTAssertTrue(titre.waitForNonExistence(timeout: 5))
    }

    /// « Oral blanc, de 15:00 à 16:00 » : 900 minutes.
    private func debut(_ lecture: String) throws -> Int {
        let heure = try XCTUnwrap(lecture.firstMatch(of: #/ de (\d\d):(\d\d) à /#), lecture)
        return try XCTUnwrap(Int(heure.1)) * 60 + XCTUnwrap(Int(heure.2))
    }

    /// Un événement à soi, glissé plus haut : il se pose, puis « Annuler » le ramène.
    func testDeplacerUnEvenementPuisAnnuler() throws {
        let app = XCUIApplication.essai()
        app.ouvrir("Agenda", "ecran-agenda")
        app.buttons["Nouvel événement"].tap()
        let titre = app.textFields["Titre"]
        XCTAssertTrue(titre.waitForExistence(timeout: 5))
        titre.tap()
        titre.typeText("Oral blanc")
        app.buttons["Ajouter"].tap()
        let bloc = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Oral blanc'")).firstMatch
        XCTAssertTrue(bloc.waitForExistence(timeout: 5))
        Thread.sleep(forTimeInterval: 1)
        if !bloc.isHittable { app.swipeUp() }
        let avant = bloc.label
        let prise = bloc.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        prise.press(forDuration: 0.8, thenDragTo: prise.withOffset(CGVector(dx: 0, dy: -64)), withVelocity: .slow, thenHoldForDuration: 1)
        XCTAssertTrue(app.buttons["Annuler"].waitForExistence(timeout: 5), "l'événement ne s'est pas déplacé")
        garder("\(theme)-Evenement-Déplacé", fond: false)
        // 64 points : une heure de la grille.
        XCTAssertEqual(try debut(bloc.label), try debut(avant) - 60, "une heure plus tôt")
        app.buttons["Annuler"].tap()
        let revenu = app.buttons[avant]
        XCTAssertTrue(revenu.waitForExistence(timeout: 5), "« Annuler » ne ramène pas l'événement")
    }

    /// Depuis la fiche d'un cours : la page s'ouvre avec son titre et le clavier, puis on retrouve l'agenda.
    func testPrendreUneNoteDepuisUnCours() throws {
        let app = XCUIApplication.essai()
        app.ouvrir("Agenda", "ecran-agenda")
        let cours = app.buttons.matching(NSPredicate(format: "label MATCHES '.*[0-9]{2}:[0-9]{2}.*'"))
        XCTAssertTrue(cours.firstMatch.waitForExistence(timeout: 5))
        // Les jours voisins sont prêts à côté : on prend un cours du jour affiché.
        try XCTUnwrap(cours.allElementsBoundByIndex.first { app.frame.contains(CGPoint(x: $0.frame.midX, y: $0.frame.minY)) }).tap()
        XCTAssertTrue(app.buttons["Prendre une note"].firstMatch.waitForExistence(timeout: 5))
        app.buttons["Prendre une note"].firstMatch.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "le clavier n'est pas prêt")
        garder("\(theme)-Note-De-Cours-Avant", fond: false)
        app.typeText("Premier point")
        Thread.sleep(forTimeInterval: 1)
        garder("\(theme)-Note-De-Cours", fond: false)
        app.boutonDuHaut().tap()
        XCTAssertTrue(cours.firstMatch.waitForExistence(timeout: 5), "l'agenda n'est pas revenu")
        garder("\(theme)-Agenda-Revenu", fond: false)
    }

    private func taches() -> XCUIApplication {
        let app = XCUIApplication.essai()
        app.ouvrir("Tâches", "ecran-taches")
        XCTAssertTrue(app.tache("Configurer le VLAN").waitForExistence(timeout: 10))
        return app
    }

    /// À faire, En cours, Fait : les nombres du contrôle segmenté.
    private func nombres(_ app: XCUIApplication) -> [Int] {
        app.segmentedControls.buttons.allElementsBoundByIndex.compactMap { $0.label.split(separator: " ").last.flatMap { Int($0) } }
    }
}
