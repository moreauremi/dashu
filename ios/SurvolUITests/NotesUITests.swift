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

    /// Le texte qui passe sous les boutons s'efface, en lecture comme en écriture.
    func testLeHautSEfface() {
        let app = notes()
        app.cells.containing(NSPredicate(format: "label BEGINSWITH 'Cours réseau'")).firstMatch.tap()
        XCTAssertTrue(app.buttons["Modifier"].waitForExistence(timeout: 10))
        let glisser = {
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.45))
                .press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.32)))
            Thread.sleep(forTimeInterval: 1)
        }
        glisser()
        garder("\(theme)-Haut-Lecture", fond: false)
        app.buttons["Modifier"].tap()
        XCTAssertTrue(app.buttons["OK"].waitForExistence(timeout: 20))
        Thread.sleep(forTimeInterval: 2)
        glisser()
        garder("\(theme)-Haut-Écriture", fond: false)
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

    /// Choisie dans la barre de l'éditeur, la photo montre son envoi, puis se pose dans la note ; on continue d'écrire.
    func testUnePhotoDansUneNote() {
        let app = notes(["-essai-envoi-lent"])
        ouvrirLEditeur(app)
        ajouterUnePhoto(app)
        XCTAssertTrue(texte(app, "Envoi de").waitForExistence(timeout: 15), "la note ne dit pas que la photo part")
        garder("\(theme)-Photo-Envoi", fond: false)
        XCTAssertTrue(texte(app, "Photo n°").waitForExistence(timeout: 20), "la photo n'arrive pas dans la note")
        garder("\(theme)-Photo-Posée", fond: false)
        app.typeText("La suite. ")
        // XCTest baisse le clavier un instant pour taper.
        Thread.sleep(forTimeInterval: 2)
        XCTAssertTrue(app.keyboards.firstMatch.isHittable, "le clavier ne revient pas après la photo")
        garder("\(theme)-Photo-Suite", fond: false)
    }

    /// Sans réseau, elle attend sur l'iPhone ; l'app relancée avec du réseau, elle se pose en rouvrant la note.
    func testUnePhotoSansReseau() {
        let app = notes(["-essai-hors-ligne"])
        // L'éditeur s'ouvre avant la coupure (10 s) : hors connexion, une note se lit seulement.
        ouvrirLEditeur(app)
        Thread.sleep(forTimeInterval: 10)
        ajouterUnePhoto(app)
        XCTAssertTrue(texte(app, "Envoi de").waitForExistence(timeout: 15), "la note ne garde pas la photo")
        garder("\(theme)-Photo-Sans-Réseau", fond: false)
        app.terminate()
        let relancee = notes()
        ouvrirLEditeur(relancee)
        XCTAssertTrue(texte(relancee, "Photo n°").waitForExistence(timeout: 20), "la photo est perdue")
    }

    /// Un serveur qui ne sait pas mettre de photo dans une note : pas de bouton.
    func testSansPhotosSurUneAnciennePage() {
        let app = notes(["-essai-ancienne-page"])
        ouvrirLEditeur(app)
        XCTAssertTrue(app.buttons["Gras"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["Ajouter une photo"].waitForExistence(timeout: 3))
        XCTAssertFalse(app.buttons["Ajouter un bloc"].exists, "la page ne sait pas ouvrir le menu : pas de « + »")
    }

    /// Le texte s'efface au-dessus de la barre, mais pas la ligne où l'on écrit, même tout en bas de l'écran.
    func testLaLigneEcriteResteLisible() {
        let app = notes()
        ouvrirLEditeur(app)
        Thread.sleep(forTimeInterval: 2)
        app.typeText((1...14).map { "Ligne \($0)\n" }.joined() + "Dernière ligne ")
        Thread.sleep(forTimeInterval: 2)
        let ligne = texte(app, "Dernière ligne")
        XCTAssertTrue(ligne.waitForExistence(timeout: 5))
        garder("\(theme)-Bas-Écriture", fond: false)
        // 24 points, à un arrondi près.
        XCTAssertLessThanOrEqual(ligne.frame.maxY, app.buttons["Gras"].frame.minY - 23, "la ligne écrite est dans le fondu")
        app.typeText("/")
        XCTAssertTrue(app.buttons["Titre 1"].waitForExistence(timeout: 5), "le menu ne s'ouvre pas")
        Thread.sleep(forTimeInterval: 1)
        garder("\(theme)-Bas-Menu", fond: false)
        XCTAssertLessThanOrEqual(ligne.frame.maxY, app.buttons["Titre 1"].frame.minY - 23, "le menu cache la ligne écrite")
    }

    /// « / » ouvre le menu de l'app, clavier ouvert ; taper filtre, toucher applique, et on continue d'écrire.
    func testLeMenuDesBlocs() {
        let app = notes()
        ouvrirLEditeur(app)
        Thread.sleep(forTimeInterval: 2)
        app.typeText("/")
        let titre = app.buttons["Titre 1"].firstMatch
        XCTAssertTrue(titre.waitForExistence(timeout: 5), "le menu ne s'ouvre pas")
        XCTAssertTrue(app.keyboards.firstMatch.exists, "le clavier s'est fermé")
        garder("\(theme)-Blocs", fond: false)
        app.typeText("cit")
        let citation = app.buttons["Citation"].firstMatch
        XCTAssertTrue(citation.waitForExistence(timeout: 5))
        XCTAssertTrue(titre.waitForNonExistence(timeout: 3), "la liste n'est pas filtrée")
        garder("\(theme)-Blocs-Filtre", fond: false)
        citation.tap()
        XCTAssertTrue(citation.waitForNonExistence(timeout: 3), "le menu reste ouvert")
        XCTAssertTrue(app.keyboards.firstMatch.exists, "choisir a fermé le clavier")
        app.typeText("suite /zzz")
        XCTAssertTrue(app.staticTexts["Aucun bloc ne correspond"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.webViews.staticTexts.matching(NSPredicate(format: "label CONTAINS '[Citation] suite'")).firstMatch.exists, "on n'écrit plus à la suite")
        garder("\(theme)-Blocs-Vide", fond: false)
    }

    /// Le « + » au début de la barre ouvre le même menu sans taper « / », clavier ouvert ; le retoucher le referme.
    func testLeBoutonPlusOuvreLeMenuDesBlocs() {
        let app = notes()
        ouvrirLEditeur(app)
        let plus = app.buttons["Ajouter un bloc"]
        XCTAssertTrue(plus.waitForExistence(timeout: 10), "pas de « + » dans la barre")
        plus.tap()
        let tableau = app.buttons["Tableau"].firstMatch
        XCTAssertTrue(tableau.waitForExistence(timeout: 5), "le menu ne s'ouvre pas")
        XCTAssertTrue(app.keyboards.firstMatch.exists, "le clavier s'est fermé")
        garder("\(theme)-Blocs-Plus", fond: false)
        plus.tap()
        XCTAssertTrue(tableau.waitForNonExistence(timeout: 3), "le menu reste ouvert")
        XCTAssertTrue(app.keyboards.firstMatch.exists, "refermer a fermé le clavier")
    }

    /// Une page d'avant n'envoie rien : l'app n'invente pas de menu.
    func testUneAnciennePageGardeSonMenu() {
        let app = notes(["-essai-ancienne-page"])
        ouvrirLEditeur(app)
        Thread.sleep(forTimeInterval: 2)
        app.typeText("/")
        XCTAssertFalse(app.buttons["Titre 1"].waitForExistence(timeout: 3))
    }

    private func ouvrirLEditeur(_ app: XCUIApplication) {
        app.cells.containing(NSPredicate(format: "label BEGINSWITH 'Cours réseau'")).firstMatch.tap()
        XCTAssertTrue(app.buttons["Modifier"].waitForExistence(timeout: 10))
        app.buttons["Modifier"].tap()
        XCTAssertTrue(app.buttons["OK"].waitForExistence(timeout: 20))
    }

    private func ajouterUnePhoto(_ app: XCUIApplication) {
        let photo = app.buttons["Ajouter une photo"].firstMatch
        XCTAssertTrue(photo.waitForExistence(timeout: 5), "pas de bouton photo")
        photo.tap()
        app.buttons["Choisir une photo"].firstMatch.tap()
        app.choisirUnePhoto()
    }

    private func texte(_ app: XCUIApplication, _ debut: String) -> XCUIElement {
        app.webViews.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", debut)).firstMatch
    }

    /// La barre d'iOS compte et surligne sans ouvrir l'éditeur ; la page, après « OK », se cherche aussi, sans remplacer.
    func testRechercherDansLaNote() {
        let app = notes()
        lire(app, "Cours réseau")
        rechercher(app, "vlan")
        // « vlan » : 2 dans le titre, 9 dans le texte, le code et le tableau.
        let compte = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS '11' OR value CONTAINS '11'")).firstMatch
        XCTAssertTrue(compte.waitForExistence(timeout: 5), "la barre ne dit pas les 11 résultats")
        XCTAssertFalse(app.buttons["Gras"].exists, "la recherche a ouvert l'éditeur")
        garder("\(theme)-Note-Recherche", fond: false)

        app.terminate()
        let page = notes()
        ouvrirLEditeur(page)
        page.buttons["OK"].tap()
        XCTAssertTrue(page.buttons["Modifier"].waitForExistence(timeout: 10))
        rechercher(page, "port")
        // « port » : deux fois dans chacun des 40 paragraphes de la page d'essai (« port », « transporte »).
        let trouves = page.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS '80' OR value CONTAINS '80'")).firstMatch
        XCTAssertTrue(trouves.waitForExistence(timeout: 5), "la barre ne dit pas les 80 résultats de la page")
        garder("\(theme)-Page-Recherche", fond: false)
        XCTAssertFalse(page.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS[c] 'remplacer'")).firstMatch.exists, "la recherche propose de remplacer")
    }

    private func rechercher(_ app: XCUIApplication, _ mot: String) {
        app.buttons["Actions de la note"].firstMatch.tap()
        let bouton = app.buttons["Rechercher dans la note"].firstMatch
        XCTAssertTrue(bouton.waitForExistence(timeout: 5))
        bouton.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "la barre de recherche ne s'ouvre pas")
        app.typeText(mot)
        Thread.sleep(forTimeInterval: 1)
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

    private func notes(_ arguments: [String] = []) -> XCUIApplication {
        let app = XCUIApplication.essai(arguments)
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
