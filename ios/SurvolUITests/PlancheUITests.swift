import XCTest

/// Une capture de chaque écran, sur les données d'essai : pour regarder l'app d'ensemble, à la demande.
///
///     TEST_RUNNER_PLANCHE=1 TEST_RUNNER_THEME=clair xcodebuild … -only-testing:SurvolUITests/PlancheUITests
@MainActor
final class PlancheUITests: XCTestCase {
    /// Un écran qui manque ne prive pas des suivants.
    override func setUp() async throws {
        continueAfterFailure = true
        try XCTSkipUnless(ProcessInfo.processInfo.environment["PLANCHE"] == "1", "à la demande")
    }

    func testAccueil() {
        let app = depuisPlus("Accueil")
        attendre(app.staticTexts["Ensuite"])
        garder("Accueil", fond: false)
        app.swipeUp()
        garder("Accueil-Bas", fond: false)
        toucher(app.buttons["Rechercher"])
        let champ = app.searchFields.firstMatch
        attendre(champ)
        champ.typeText("vlan")
        attendre(app.tache("Configurer le VLAN"))
        garder("Recherche", fond: false)
        champ.typeText("zzz")
        Thread.sleep(forTimeInterval: 2)
        garder("Recherche-Sans-Resultat", fond: false)
    }

    func testTaches() {
        let app = XCUIApplication.essai()
        app.ouvrir("Tâches", "ecran-taches")
        let tache = app.tache("Configurer le VLAN")
        attendre(tache)
        garder("Taches", fond: false)
        tache.press(forDuration: 1.2)
        attendre(app.buttons["Ouvrir"])
        garder("Taches-Appui-Long", fond: false)
        toucher(app.buttons["Ouvrir"])
        attendre(app.navigationBars["Tâche"])
        garder("Taches-Fiche", fond: false)
        app.fermer("Tâche")
        toucher(app.buttons["Nouvelle tâche"])
        attendre(app.navigationBars["Nouvelle tâche"])
        app.typeText("Rendre le TP")
        garder("Taches-Ajout", fond: false)
    }

    func testNotes() {
        let app = XCUIApplication.essai()
        app.ouvrir("Notes", "ecran-notes")
        let note = app.cells.containing(NSPredicate(format: "label BEGINSWITH 'Cours réseau'")).firstMatch
        attendre(note)
        garder("Notes", fond: false)
        note.press(forDuration: 1.2)
        attendre(app.buttons["Partager le texte"])
        garder("Notes-Appui-Long", fond: false)
        toucher(app.buttons["Ouvrir"])
        attendre(app.buttons["Modifier"])
        garder("Notes-Lecture", fond: false)
        toucher(app.buttons["Modifier"])
        let page = app.webViews.firstMatch
        attendre(page)
        Thread.sleep(forTimeInterval: 3)
        page.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.4)).tap()
        attendre(app.keyboards.firstMatch)
        garder("Notes-Ecriture", fond: false)
    }

    func testFichiers() {
        let app = XCUIApplication.essai()
        app.ouvrir("Fichiers", "ecran-fichiers-espaces")
        garder("Fichiers", fond: false)
        app.cells.containing(NSPredicate(format: "label BEGINSWITH 'École'")).firstMatch.tap()
        attendre(app.navigationBars["École"])
        garder("Fichiers-Espace", fond: false)
        let dossier = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Dossier, '")).firstMatch
        if dossier.exists {
            dossier.tap()
            Thread.sleep(forTimeInterval: 1)
            garder("Fichiers-Dossier", fond: false)
            app.boutonDuHaut().tap()
            Thread.sleep(forTimeInterval: 1)
        }
        let pdf = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS '.pdf'")).firstMatch
        toucher(pdf)
        Thread.sleep(forTimeInterval: 6)
        garder("Fichiers-Apercu", fond: false)
    }

    func testCorbeille() {
        let app = depuisPlus("Réglages")
        garder("Reglages", fond: false)
        toucher(app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Corbeille'")).firstMatch)
        attendre(app.navigationBars["Corbeille"])
        Thread.sleep(forTimeInterval: 1)
        garder("Corbeille", fond: false)
        app.boutonDuHaut().tap()
        toucher(app.buttons["Compte"].firstMatch)
        attendre(app.navigationBars["Compte"])
        garder("Compte", fond: false)
        app.swipeUp()
        garder("Compte-Bas", fond: false)
        app.swipeDown()
        toucher(app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Appareils connectés'")).firstMatch)
        attendre(app.navigationBars["Appareils connectés"])
        garder("Compte-Appareils", fond: false)
    }

    func testCorbeillePleine() {
        let app = XCUIApplication.essai()
        app.ouvrir("Notes", "ecran-notes")
        let note = app.cells.containing(NSPredicate(format: "label BEGINSWITH 'Cours réseau'")).firstMatch
        attendre(note)
        note.press(forDuration: 1.2)
        toucher(app.buttons["Supprimer"])
        Thread.sleep(forTimeInterval: 1)
        garder("Notes-Annuler", fond: false)
        app.ouvrir("Plus", "ecran-plus")
        toucher(app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Réglages'")).firstMatch)
        toucher(app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Corbeille'")).firstMatch)
        attendre(app.navigationBars["Corbeille"])
        Thread.sleep(forTimeInterval: 1)
        garder("Corbeille-Pleine", fond: false)
    }

    func testAgenda() {
        let app = XCUIApplication.essai()
        app.ouvrir("Agenda", "ecran-agenda")
        Thread.sleep(forTimeInterval: 1)
        garder("Agenda-Jour", fond: false)
        let evenement = app.buttons.matching(NSPredicate(format: "label MATCHES '.*[0-9]{2}:[0-9]{2}.*'")).firstMatch
        if evenement.waitForExistence(timeout: 3), evenement.isHittable {
            evenement.tap()
            Thread.sleep(forTimeInterval: 1)
            garder("Agenda-Fiche", fond: false)
            app.boutonDuHaut().tap()
            Thread.sleep(forTimeInterval: 1)
        }
        app.boutonDuHaut().tap()
        Thread.sleep(forTimeInterval: 1)
        garder("Agenda-Mois", fond: false)
    }

    /// Le mois au nom le plus long à côté de l'espace au nom le plus long : ils partagent une ligne.
    func testAgendaSeptembre() {
        let app = XCUIApplication.essai()
        app.ouvrir("Agenda", "ecran-agenda")
        app.boutonDuHaut().tap()
        toucher(app.buttons["Espace : Perso"])
        toucher(app.buttons["Projet GSB"])
        attendre(app.buttons["Espace : Projet GSB"])
        for _ in 0..<12 where !app.navigationBars["Septembre"].exists {
            app.swipeRight()
            Thread.sleep(forTimeInterval: 0.7)
        }
        attendre(app.navigationBars["Septembre"])
        garder("Agenda-Septembre", fond: false)
    }

    /// Une autre année s'écrit après le mois : le titre a encore moins de place. Janvier 2027, puis le septembre d'après.
    func testAgendaUneAutreAnnee() {
        let app = XCUIApplication.essai()
        app.ouvrir("Agenda", "ecran-agenda")
        app.boutonDuHaut().tap()
        toucher(app.buttons["Espace : Perso"])
        toucher(app.buttons["Projet GSB"])
        attendre(app.buttons["Espace : Projet GSB"])
        let annee = Calendar(identifier: .gregorian).component(.year, from: Date()) + 1
        for (mois, debut) in [("Janvier", "Janv"), ("Septembre", "Sept")] {
            let barre = app.navigationBars.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND identifier ENDSWITH %@", debut, " \(annee)")).firstMatch
            for _ in 0..<13 where !barre.exists {
                app.swipeLeft()
                Thread.sleep(forTimeInterval: 0.7)
            }
            attendre(barre)
            garder("Agenda-\(mois)-Autre-Année", fond: false)
        }
    }

    func testRevisions() {
        let app = depuisPlus("Révisions")
        attendre(app.buttons["Commencer"].firstMatch)
        garder("Revisions", fond: false)
        toucher(app.buttons["Commencer"])
        attendre(app.navigationBars["1 sur 4"])
        garder("Revisions-Question", fond: false)
        toucher(app.buttons["Voir la réponse"])
        attendre(app.buttons["Je savais"])
        garder("Revisions-Reponse", fond: false)
    }

    func testMinuteur() {
        let app = depuisPlus("Minuteur")
        attendre(app.buttons["Démarrer"])
        garder("Minuteur", fond: false)
        toucher(app.buttons["Démarrer"])
        Thread.sleep(forTimeInterval: 2)
        garder("Minuteur-En-Cours", fond: false)
    }

    func testCandidatures() {
        let app = depuisPlus("Candidatures")
        attendre(app.tache("Orange Cyberdéfense"))
        garder("Candidatures", fond: false)
        toucher(app.tache("Orange Cyberdéfense"))
        attendre(app.navigationBars["Candidature"])
        garder("Candidatures-Fiche", fond: false)
    }

    func testMessages() {
        let app = depuisPlus("Messages")
        attendre(app.buttons["Nouvelle conversation"])
        garder("Messages", fond: false)
        toucher(app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Hugo Lambert'")).firstMatch)
        Thread.sleep(forTimeInterval: 2)
        garder("Messages-Fil", fond: false)
        // En très grand texte, le haut de la bulle passe sous la barre : c'est son milieu qui compte.
        let bulle = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Hugo'")).allElementsBoundByIndex
            .last { $0.isHittable && $0.frame.midY > 180 }
        XCTAssertNotNil(bulle, "aucune bulle à toucher")
        bulle?.press(forDuration: 1.2)
        let signaler = app.buttons["Signaler ce message"].firstMatch
        attendre(signaler)
        garder("Messages-Menu", fond: false)
        toucher(signaler)
        attendre(app.navigationBars["Signaler"])
        garder("Messages-Signaler", fond: false)
    }

    func testPlusEtConnexion() {
        let app = XCUIApplication.essai()
        app.ouvrir("Plus", "ecran-plus")
        garder("Plus", fond: false)
        app.terminate()
        let neuve = XCUIApplication()
        neuve.launch()
        attendre(neuve.buttons["Se connecter"])
        garder("Connexion", fond: false)
    }

    /// Une page que le serveur ne connaît pas encore.
    func testErreur() {
        let app = depuisPlus("Révisions", ["-essai-ancien-serveur"])
        attendre(app.buttons["Réessayer"])
        garder("Erreur-Pas-Encore-Disponible", fond: false)
    }

    func testHorsConnexion() {
        let app = XCUIApplication.essai(["-essai-hors-ligne"])
        app.ouvrir("Notes", "ecran-notes")
        app.ouvrir("Tâches", "ecran-taches")
        attendre(app.tache("Configurer le VLAN"))
        Thread.sleep(forTimeInterval: 11)
        app.swipeDown()
        Thread.sleep(forTimeInterval: 3)
        garder("Hors-Connexion", fond: false)
        app.ouvrir("Agenda", "ecran-agenda")
        Thread.sleep(forTimeInterval: 2)
        garder("Hors-Connexion-Agenda", fond: false)
    }

    // MARK: Outils

    /// Un écran rangé dans Plus.
    private func depuisPlus(_ ecran: String, _ arguments: [String] = []) -> XCUIApplication {
        let app = XCUIApplication.essai(arguments)
        app.ouvrir("Plus", "ecran-plus")
        toucher(app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", ecran)).firstMatch)
        Thread.sleep(forTimeInterval: 1)
        return app
    }

    private func attendre(_ element: XCUIElement) { XCTAssertTrue(element.firstMatch.waitForExistence(timeout: 10), "\(element) manque") }

    /// Descend jusqu'à l'élément, puis le touche.
    private func toucher(_ element: XCUIElement) {
        let cible = element.firstMatch
        _ = cible.waitForExistence(timeout: 5)
        for _ in 0..<4 where !(cible.exists && cible.isHittable) { XCUIApplication().swipeUp() }
        if cible.exists { cible.tap() } else { XCTFail("\(element) manque") }
    }
}
