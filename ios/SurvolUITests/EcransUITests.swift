import XCTest

/// Accueil, recherche, Fichiers, Plus et Réglages, sur les données d'essai : ils s'ouvrent, et chacun a sa capture.
@MainActor
final class EcransUITests: XCTestCase {
    override func setUp() async throws { continueAfterFailure = false }

    func testAccueilEtRecherche() {
        let app = plus()
        app.buttons["Accueil"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["Notes récentes"].waitForExistence(timeout: 10) || app.staticTexts["Aujourd’hui"].exists)
        garder("\(theme)-Accueil", fond: false)
        app.swipeUp()
        garder("\(theme)-Accueil-Bas", fond: false)
        // Une note s'ouvre dans le vrai écran, et le retour rend l'Accueil.
        app.buttons.matching(NSPredicate(format: "label CONTAINS 'Cours réseau'")).firstMatch.tap()
        XCTAssertTrue(app.buttons["Modifier"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'sépare des machines'")).firstMatch.waitForExistence(timeout: 10))
        garder("\(theme)-Accueil-Note", fond: false)
        app.boutonDuHaut().tap()
        XCTAssertTrue(app.staticTexts["Notes récentes"].waitForExistence(timeout: 5))
        app.terminate()

        let autre = plus()
        autre.buttons["Rechercher"].firstMatch.tap()
        let champ = autre.searchFields.firstMatch
        XCTAssertTrue(champ.waitForExistence(timeout: 5))
        garder("\(theme)-Recherche-Vide", fond: false)
        champ.typeText("vlan")
        XCTAssertTrue(autre.tache("Configurer le VLAN").waitForExistence(timeout: 10))
        garder("\(theme)-Recherche", fond: false)
        // Glisser dans la liste, au-dessus du clavier : sur un iPhone neuf, il montre son mode d'emploi et avale le geste.
        autre.coordinate(withNormalizedOffset: CGVector(dx: 0.4, dy: 0.45))
            .press(forDuration: 0.05, thenDragTo: autre.coordinate(withNormalizedOffset: CGVector(dx: 0.4, dy: 0.12)))
        autre.buttons.matching(NSPredicate(format: "label CONTAINS '.pdf'")).firstMatch.tap()
        XCTAssertTrue(autre.otherElements["QLPreviewControllerView"].waitForExistence(timeout: 10) || autre.navigationBars.matching(NSPredicate(format: "identifier CONTAINS 'VLAN'")).firstMatch.exists)
        XCTAssertTrue(
            autre.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'Fichier d’essai' OR value CONTAINS 'Fichier d’essai'"))
                .firstMatch.waitForExistence(timeout: 40), "le PDF ne s'affiche pas"
        )
        garder("\(theme)-Recherche-Fichier", fond: false)
    }

    /// L'appui long de l'Accueil : le menu du système, avec un aperçu, sur une tâche puis sur une note.
    func testAppuiLongDansLAccueil() {
        let app = plus()
        app.buttons["Accueil"].firstMatch.tap()
        let tache = app.tache("Configurer le VLAN")
        XCTAssertTrue(tache.waitForExistence(timeout: 10))
        for _ in 0..<3 where !tache.isHittable { app.swipeUp() }
        tache.press(forDuration: 1.2)
        XCTAssertTrue(app.buttons["Ouvrir"].waitForExistence(timeout: 5), "pas de menu sur une tâche")
        XCTAssertTrue(app.buttons["En cours"].exists)
        garder("\(theme)-Appui-Tâche", fond: false)
        app.buttons["Supprimer"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["Supprimer cette tâche ?"].waitForExistence(timeout: 5), "la suppression ne demande rien")
        // Une bulle, sans « Annuler » : toucher à côté la ferme.
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.08)).tap()
        XCTAssertTrue(app.staticTexts["Supprimer cette tâche ?"].waitForNonExistence(timeout: 5))

        let note = app.buttons.matching(NSPredicate(format: "label CONTAINS 'Cours réseau'")).firstMatch
        for _ in 0..<4 where !(note.exists && note.isHittable) { app.swipeUp() }
        note.press(forDuration: 1.2)
        XCTAssertTrue(app.buttons["Partager le texte"].waitForExistence(timeout: 5), "pas de menu sur une note")
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'sépare des machines'")).firstMatch.waitForExistence(timeout: 5), "l'aperçu n'a pas le texte de la note")
        garder("\(theme)-Appui-Note", fond: false)
        app.buttons["Ouvrir"].tap()
        XCTAssertTrue(app.buttons["Modifier"].waitForExistence(timeout: 10), "« Ouvrir » n'ouvre pas la note")
    }

    /// Supprimer une note ouverte depuis l'Accueil : on revient à la liste, sans elle ; « Annuler » la rend.
    func testSupprimerUneNoteDepuisLAccueil() {
        let app = plus()
        app.buttons["Accueil"].firstMatch.tap()
        let note = app.buttons.matching(NSPredicate(format: "label CONTAINS 'Cours réseau'")).firstMatch
        for _ in 0..<4 where !(note.exists && note.isHittable) { app.swipeUp() }
        note.tap()
        XCTAssertTrue(app.buttons["Actions de la note"].waitForExistence(timeout: 10))
        app.buttons["Actions de la note"].tap()
        app.buttons["Supprimer"].tap()
        XCTAssertTrue(app.staticTexts["Note dans la corbeille"].waitForExistence(timeout: 5))
        // Sans attendre : l'avis part au bout de 5 secondes.
        XCTAssertTrue(note.waitForNonExistence(timeout: 5), "la note est encore dans l'Accueil")
        app.buttons["Annuler"].firstMatch.tap()
        XCTAssertTrue(note.waitForExistence(timeout: 5), "la note n'est pas revenue")
    }

    func testFichiers() {
        let app = XCUIApplication.essai()
        app.ouvrir("Fichiers", "ecran-fichiers-espaces")
        garder("\(theme)-Fichiers", fond: false)
        app.cells.containing(NSPredicate(format: "label BEGINSWITH 'École'")).firstMatch.tap()
        XCTAssertTrue(app.navigationBars["École"].waitForExistence(timeout: 5))
        garder("\(theme)-Fichiers-École", fond: false)
    }

    /// Une photo envoyée pendant qu'on change d'onglet, et de dossier, n'arrive qu'une fois.
    func testUnEnvoiPendantUnChangementDOnglet() {
        let app = XCUIApplication.essai(["-essai-envoi-lent"])
        app.ouvrir("Fichiers", "ecran-fichiers-espaces")
        app.cells.containing(NSPredicate(format: "label BEGINSWITH 'École'")).firstMatch.tap()
        let photos = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Image, '"))
        XCTAssertTrue(app.buttons["Ajouter"].firstMatch.waitForExistence(timeout: 5))
        let avant = photos.count
        app.buttons["Ajouter"].firstMatch.tap()
        app.buttons["Photos et vidéos"].firstMatch.tap()
        app.choisirUnePhoto()
        let envoi = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Envoi de '")).firstMatch
        XCTAssertTrue(envoi.waitForExistence(timeout: 10), "l'envoi ne se montre pas")
        garder("\(theme)-Envoi", fond: false)
        app.ouvrir("Notes", "ecran-notes")
        app.ouvrir("Tâches", "ecran-taches")
        app.tabBars.buttons["Fichiers"].firstMatch.tap()
        XCTAssertTrue(envoi.waitForNonExistence(timeout: 20), "l'envoi ne finit pas")
        // Un second envoi, s'il y en avait un, serait arrivé.
        Thread.sleep(forTimeInterval: 7)
        garder("\(theme)-Envoi-Fini", fond: false)
        XCTAssertEqual(photos.count, avant + 1)
    }

    /// Candidatures, depuis Plus : la liste par étape, une fiche, une création, un changement d'étape par le menu.
    func testCandidatures() {
        let app = plus()
        let lien = app.buttons["Candidatures"].firstMatch
        for _ in 0..<3 where !lien.isHittable { app.swipeUp() }
        lien.tap()
        XCTAssertTrue(app.navigationBars["Candidatures"].waitForExistence(timeout: 5))
        let aRelancer = app.tache("Orange Cyberdéfense")
        XCTAssertTrue(aRelancer.waitForExistence(timeout: 10), "la candidature à relancer manque")
        garder("\(theme)-Candidatures")

        aRelancer.tap()
        XCTAssertTrue(app.navigationBars["Candidature"].waitForExistence(timeout: 5))
        garder("\(theme)-Candidature")
        app.navigationBars["Candidature"].buttons.firstMatch.tap()

        app.buttons["Nouvelle candidature"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Nouvelle candidature"].waitForExistence(timeout: 5))
        app.textFields["Entreprise ou école"].tap()
        app.typeText("Acme")
        garder("\(theme)-Candidature-Ajout", fond: false)
        app.navigationBars.buttons["Ajouter"].tap()
        let acme = app.tache("Acme")
        XCTAssertTrue(acme.waitForExistence(timeout: 5), "la candidature créée ne s'affiche pas")

        acme.press(forDuration: 1.2)
        // Le menu, pas le contrôle segmenté : lui n'est pas dans une liste.
        app.collectionViews.buttons["Entretien"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["Déplacée dans « Entretien »"].waitForExistence(timeout: 5))
        XCTAssertTrue(acme.waitForNonExistence(timeout: 5), "la candidature est encore dans « À envoyer »")
        app.segmentedControls.buttons["Entretien"].tap()
        XCTAssertTrue(acme.waitForExistence(timeout: 5))
    }

    func testPlusEtReglages() {
        let app = plus()
        garder("\(theme)-Plus", fond: false)
        app.swipeUp()
        app.buttons["Réglages"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Réglages"].waitForExistence(timeout: 5))
        garder("\(theme)-Réglages", fond: false)
        let barre = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Barre du bas'")).firstMatch
        for _ in 0..<3 where !barre.isHittable { app.swipeUp() }
        barre.tap()
        XCTAssertTrue(app.navigationBars["Barre du bas"].waitForExistence(timeout: 5))
        garder("\(theme)-Barre", fond: false)

        // Glisser « Notes » en tête : la vraie barre suit.
        // Descendre réduit la barre à un seul bouton : remonter la rend entière.
        app.swipeDown()
        let onglets = app.onglets
        XCTAssertEqual(onglets.element(boundBy: 0).label, "Tâches")
        let poignees = app.collectionViews.firstMatch.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Réorganiser'"))
        XCTAssertEqual(poignees.element(boundBy: 2).label, "Réorganiser Notes")
        poignees.element(boundBy: 2).press(forDuration: 0.6, thenDragTo: poignees.element(boundBy: 0), withVelocity: .slow, thenHoldForDuration: 0.3)
        garder("\(theme)-Barre-Glissée", fond: false)
        // La barre suit quand la ligne est posée.
        let suit = expectation(for: NSPredicate { _, _ in MainActor.assumeIsolated { onglets.element(boundBy: 0).label == "Notes" } }, evaluatedWith: nil)
        wait(for: [suit], timeout: 5)
        garder("\(theme)-Barre-Suivie", fond: false)
    }

    /// Révisions depuis Plus : retourner la carte, répondre au bouton, puis en glissant.
    func testUneSeanceDeRevision() {
        let app = plus()
        app.buttons["Révisions"].firstMatch.tap()
        let commencer = app.buttons["Commencer"].firstMatch
        XCTAssertTrue(commencer.waitForExistence(timeout: 10))
        garder("\(theme)-Révisions", fond: false)
        commencer.tap()
        XCTAssertTrue(app.navigationBars["1 sur 4"].waitForExistence(timeout: 5))
        app.buttons["Voir la réponse"].tap()
        XCTAssertTrue(app.buttons["Je savais"].waitForExistence(timeout: 5))
        garder("\(theme)-Séance-Réponse", fond: false)
        app.buttons["Je savais"].tap()
        XCTAssertTrue(app.navigationBars["2 sur 4"].waitForExistence(timeout: 5))
        let carte = app.descendants(matching: .any)["carte"].firstMatch
        carte.swipeLeft()
        XCTAssertTrue(app.navigationBars["2 sur 4"].exists, "glisser sans avoir vu la réponse ne répond pas")
        carte.tap()
        XCTAssertTrue(app.buttons["À revoir"].waitForExistence(timeout: 5))
        carte.swipeLeft()
        XCTAssertTrue(app.navigationBars["3 sur 4"].waitForExistence(timeout: 5))
    }

    /// Quittée en route, la séance reprend à la même fiche, du même côté.
    func testReprendreUneSeance() {
        let app = plus()
        app.buttons["Révisions"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Commencer"].firstMatch.waitForExistence(timeout: 10))
        app.buttons["Commencer"].firstMatch.tap()
        app.buttons["Voir la réponse"].tap()
        app.buttons["Je savais"].tap()
        XCTAssertTrue(app.navigationBars["2 sur 4"].waitForExistence(timeout: 5))
        app.buttons["Voir la réponse"].tap()
        XCTAssertTrue(app.buttons["Je savais"].waitForExistence(timeout: 5))
        app.buttons["Quitter la séance"].tap()
        XCTAssertTrue(app.buttons["Reprendre"].firstMatch.waitForExistence(timeout: 5))
        garder("\(theme)-Séance-Reprendre", fond: false)
        app.buttons["Reprendre"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["2 sur 4"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Je savais"].exists, "la carte n'est plus du côté de la réponse")
    }

    /// Une date écrite dans la phrase se propose : un toucher ajoute la tâche, avec un titre propre.
    func testUneDateTapeeSePropose() {
        let app = XCUIApplication.essai()
        app.ouvrir("Tâches", "ecran-taches")
        app.buttons["Nouvelle tâche"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Nouvelle tâche"].waitForExistence(timeout: 5))
        app.typeText("Rendre le rapport demain 14h")
        let proposee = app.buttons["date-proposee"].firstMatch
        XCTAssertTrue(proposee.waitForExistence(timeout: 5))
        XCTAssertEqual(proposee.label, "Ajouter « Rendre le rapport » pour demain à 14:00")
        garder("\(theme)-Date-Proposée", fond: false)
        proposee.tap()
        app.navigationBars["Nouvelle tâche"].buttons.firstMatch.tap()
        let ajoutee = app.tache("Rendre le rapport")
        for _ in 0..<4 where !ajoutee.waitForExistence(timeout: 1) { app.swipeUp() }
        XCTAssertTrue(ajoutee.exists)
    }

    /// À la fermeture de la feuille, la liste va jusqu'à la tâche ajoutée, même rangée dans « Demain » hors de l'écran.
    func testLaTacheAjouteeSeMontre() {
        let app = XCUIApplication.essai()
        app.ouvrir("Tâches", "ecran-taches")
        app.buttons["Nouvelle tâche"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Nouvelle tâche"].waitForExistence(timeout: 5))
        app.typeText("Rendre le rapport demain 14h")
        let proposee = app.buttons["date-proposee"].firstMatch
        XCTAssertTrue(proposee.waitForExistence(timeout: 5))
        // Le clavier du simulateur se replie pendant la frappe, et la feuille remonte ensuite.
        Thread.sleep(forTimeInterval: 2)
        proposee.tap()
        XCTAssertTrue(proposee.waitForNonExistence(timeout: 5), "la tâche n'est pas ajoutée")
        app.navigationBars["Nouvelle tâche"].buttons.firstMatch.tap()
        let ajoutee = app.tache("Rendre le rapport")
        XCTAssertTrue(ajoutee.waitForExistence(timeout: 5), "la liste n'est pas allée à la tâche")
        XCTAssertTrue(ajoutee.isHittable, "la ligne est hors de l'écran")
        garder("\(theme)-Tache-Ajoutee", fond: false)
    }

    /// Le jour, la priorité et l'espace se choisissent au-dessus du clavier, qui reste ouvert ; on continue d'écrire.
    func testLesPucesGardentLeClavier() {
        let app = XCUIApplication.essai()
        app.ouvrir("Tâches", "ecran-taches")
        app.buttons["Nouvelle tâche"].firstMatch.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
        app.typeText("Ranger ")
        for (puce, choix, valeur) in [("Échéance", "Demain", "demain"), ("Priorité", "Haute", "haute"), ("Espace", "École", "École")] {
            let bouton = app.buttons["puce-\(puce)"].firstMatch
            XCTAssertTrue(bouton.waitForExistence(timeout: 5), "pas de puce « \(puce) »")
            bouton.tap()
            // Le formulaire a aussi un bouton « Demain », sous le menu : le dernier est celui du menu.
            let element = app.buttons.matching(NSPredicate(format: "label == %@", choix)).allElementsBoundByIndex.last { $0.isHittable }
            garder("\(theme)-Puce-\(puce)", fond: false)
            element?.tap()
            XCTAssertNotNil(element, "« \(choix) » n'est pas dans le menu")
            let choisie = expectation(for: NSPredicate(format: "value == %@", valeur), evaluatedWith: bouton)
            wait(for: [choisie], timeout: 5)
            XCTAssertTrue(app.keyboards.firstMatch.isHittable, "choisir « \(choix) » a fermé le clavier")
        }
        app.typeText("le bureau")
        XCTAssertTrue(app.descendants(matching: .any).matching(NSPredicate(format: "value == 'Ranger le bureau'")).firstMatch.waitForExistence(timeout: 5), "on n'écrit plus à la suite")
        garder("\(theme)-Puces", fond: false)
    }

    /// Tout ce qui est en retard part à demain, et « Annuler » le rend.
    func testReporterLeRetard() {
        let app = XCUIApplication.essai()
        app.ouvrir("Tâches", "ecran-taches")
        let reporter = app.buttons["Reporter à demain tout ce qui est en retard"].firstMatch
        XCTAssertTrue(reporter.waitForExistence(timeout: 10))
        reporter.tap()
        XCTAssertTrue(reporter.waitForNonExistence(timeout: 5), "il reste du retard")
        garder("\(theme)-Tâches-Reportées", fond: false)
        app.buttons["Annuler"].firstMatch.tap()
        XCTAssertTrue(reporter.waitForExistence(timeout: 5), "le retard n'est pas revenu")
    }

    /// Un tableau depuis Plus : plein écran, une tâche tirée du post-it, puis la liste.
    func testUnTableau() {
        let app = plus()
        let lien = app.buttons["Tableaux"].firstMatch
        for _ in 0..<3 where !lien.isHittable { app.swipeUp() }
        lien.tap()
        let plan = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Plan du réseau'")).firstMatch
        XCTAssertTrue(plan.waitForExistence(timeout: 10))
        garder("\(theme)-Tableaux", fond: false)
        plan.tap()
        let postit = app.buttons["Ajouter un post-it"].firstMatch
        XCTAssertTrue(postit.waitForExistence(timeout: 10))
        expectation(for: NSPredicate(format: "isEnabled == true"), evaluatedWith: postit)
        waitForExpectations(timeout: 10)
        postit.tap()
        let tache = app.buttons["Créer une tâche avec le texte choisi"].firstMatch
        expectation(for: NSPredicate(format: "isEnabled == true"), evaluatedWith: tache)
        waitForExpectations(timeout: 5)
        tache.tap()
        XCTAssertTrue(app.staticTexts["Tâche ajoutée pour aujourd’hui"].waitForExistence(timeout: 5))
        garder("\(theme)-Tableau", fond: false)
        app.navigationBars.buttons.firstMatch.tap()
        XCTAssertTrue(plan.waitForExistence(timeout: 5))
    }

    func testLeMinuteur() {
        let app = plus()
        let ligne = app.buttons["Minuteur"].firstMatch
        for _ in 0..<3 where !(ligne.exists && ligne.isHittable) { app.swipeUp() }
        ligne.tap()
        XCTAssertTrue(app.buttons["Démarrer"].waitForExistence(timeout: 10))
        garder("\(theme)-Minuteur", fond: false)
    }

    /// Exigence 23 : une feuille ouverte ne se voit pas dans le sélecteur d'apps. À regarder sur la capture.
    func testSelecteurDApps() {
        let app = XCUIApplication.essai()
        app.ouvrir("Tâches", "ecran-taches")
        app.buttons["Nouvelle tâche"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Nouvelle tâche"].waitForExistence(timeout: 5))
        app.typeText("Brouillon secret")
        let ecran = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        let bas = ecran.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.999))
        bas.press(
            forDuration: 0.05, thenDragTo: ecran.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)),
            withVelocity: .slow, thenHoldForDuration: 1
        )
        garder("\(theme)-Sélecteur", fond: false)
        app.activate()
        XCTAssertTrue(app.navigationBars["Nouvelle tâche"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.boutonDuHaut("Nouvelle tâche").isHittable, "le rideau est resté")
        XCTAssertTrue(app.descendants(matching: .any).matching(NSPredicate(format: "value == 'Brouillon secret'")).firstMatch.exists, "le texte tapé est perdu")
        garder("\(theme)-Retour", fond: false)
    }

    private func plus() -> XCUIApplication {
        let app = XCUIApplication.essai()
        app.ouvrir("Plus", "ecran-plus")
        return app
    }
}
