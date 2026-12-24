import XCTest

/// Parcourt les écrans et garde une capture de chacun, dans le thème du simulateur (`ios/Config/tester.sh` le règle
/// et le nomme dans `THEME`) : la CI les publie (branche `captures-ios`).
@MainActor
final class CapturesUITests: XCTestCase {
    override func setUp() async throws { continueAfterFailure = false }

    func testEcrans() { parcourir(theme, []) }

    func testTresGrandTexte() {
        parcourir("grand-texte", ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXL"])
    }

    private func parcourir(_ mode: String, _ arguments: [String]) {
        // La connexion : l'app comme au premier lancement, sans données d'essai.
        var app = XCUIApplication()
        app.launchArguments = arguments
        app.launch()
        XCTAssertTrue(app.buttons["Se connecter"].waitForExistence(timeout: 30), "l'écran de connexion ne s'affiche pas")
        garder("\(mode)-Connexion")
        app.terminate()

        app = .essai(arguments)
        // La barre suit `mobile_tabs` des données d'essai ; l'Accueil est alors dans Plus.
        for (nom, ecran) in [("Notes", "ecran-notes"), ("Fichiers", "ecran-fichiers-espaces"), ("Plus", "ecran-plus")] {
            app.ouvrir(nom, ecran)
            garder("\(mode)-\(nom)")
        }

        app.ouvrir("Tâches", "ecran-taches")
        XCTAssertTrue(app.tache("Rendre le dossier").waitForExistence(timeout: 10))
        garder("\(mode)-Tâches")
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Espace :'")).firstMatch.tap()
        XCTAssertTrue(app.buttons["Gérer les espaces"].waitForExistence(timeout: 5))
        garder("\(mode)-Espaces", fond: false)
        // Le même espace : le menu se referme, rien ne change.
        app.buttons["Perso"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Gérer les espaces"].waitForNonExistence(timeout: 5))
        app.buttons["Nouvelle tâche"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Nouvelle tâche"].waitForExistence(timeout: 5))
        garder("\(mode)-Ajout", fond: false)
        app.fermer("Nouvelle tâche")
        // En très grand texte, sur un petit écran, la ligne commence sous la barre d'onglets.
        let vlan = app.tache("Configurer le VLAN")
        for _ in 0..<8 where !vlan.exists || vlan.frame.minY > app.frame.height * 0.6 { app.swipeUp(velocity: .slow) }
        app.tache("Configurer le VLAN").coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0.1)).tap()
        XCTAssertTrue(app.navigationBars["Tâche"].waitForExistence(timeout: 5))
        garder("\(mode)-Fiche")

        app.ouvrir("Agenda", "ecran-agenda")
        garder("\(mode)-Agenda")
        journeeAvecFormation(app, grille: arguments.isEmpty)
        garder("\(mode)-Agenda-Formation")
        // Sur un écran large, le Mois est déjà à côté du Jour.
        let retour = app.buttons["BackButton"].firstMatch
        if retour.exists {
            retour.tap()
            garder("\(mode)-Agenda-Mois")
        }
    }

    /// Le mardi de cette semaine : une formation de 9 h à 17 h 30 dans l'en-tête, deux rendez-vous dans la grille.
    /// En très grand texte, une liste : le rendez-vous peut être plus bas que l'écran, donc absent.
    private func journeeAvecFormation(_ app: XCUIApplication, grille: Bool) {
        app.versMardi()
        let formation = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Formation sécurité'")).firstMatch
        XCTAssertTrue(formation.waitForExistence(timeout: 5), "la formation ne s'affiche pas")
        guard grille else { return }
        let visite = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Visite de la salle'")).firstMatch
        XCTAssertTrue(visite.waitForExistence(timeout: 5), "le rendez-vous ne s'affiche pas")
        XCTAssertLessThanOrEqual(formation.frame.maxY, visite.frame.minY, "la formation n'est pas au-dessus de la grille")
    }
}

@MainActor
extension XCTestCase {
    /// Le thème du simulateur, nommé par `ios/Config/tester.sh`.
    var theme: String { ProcessInfo.processInfo.environment["THEME"] ?? "clair" }

    /// Une capture, et le contrôle du thème : le bord gauche de l'écran est toujours le fond.
    func garder(_ nom: String, fond: Bool = true) {
        // La fin de la transition.
        Thread.sleep(forTimeInterval: 1)
        let ecran = XCUIScreen.main.screenshot()
        let capture = XCTAttachment(screenshot: ecran)
        capture.name = nom
        capture.lifetime = .keepAlways
        add(capture)
        guard fond else { return }
        let clarte = Self.clarteDuBord(ecran.image)
        XCTAssertTrue(theme == "sombre" ? clarte < 0.3 : clarte > 0.7, "« \(nom) » n'est pas en \(theme) (clarté \(clarte))")
    }

    /// La luminosité moyenne, de 0 à 1, d'une fine bande à gauche, au milieu de la hauteur.
    private static func clarteDuBord(_ image: UIImage) -> Double {
        guard let source = image.cgImage else { return .nan }
        let bande = CGRect(x: 2, y: source.height / 4, width: 6, height: source.height / 3)
        var pixel = [UInt8](repeating: 0, count: 4)
        guard let morceau = source.cropping(to: bande), let toile = CGContext(
            data: &pixel, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
            space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else { return .nan }
        toile.interpolationQuality = .medium
        toile.draw(morceau, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        return (0.299 * Double(pixel[0]) + 0.587 * Double(pixel[1]) + 0.114 * Double(pixel[2])) / 255
    }
}

@MainActor
extension XCUIApplication {
    /// L'app lancée sur les données d'essai.
    static func essai(_ arguments: [String] = []) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-essai"] + arguments
        app.launch()
        return app
    }

    /// Les boutons de la barre d'onglets, dans l'ordre. L'iPhone Duo replié la met à la verticale, à droite, hors de `tabBars` :
    /// ils sont alors dans une barre d'outils.
    var onglets: XCUIElementQuery {
        let ailleurs = toolbars.buttons.matching(NSPredicate(format: "label IN {'Accueil', 'Tâches', 'Agenda', 'Notes', 'Fichiers', 'Plus'}"))
        // Pas `tabBars.firstMatch` : le Duo a une barre vide.
        for _ in 0..<60 {
            if tabBars.buttons.firstMatch.exists { return tabBars.buttons }
            if ailleurs.firstMatch.exists { return ailleurs }
            Thread.sleep(forTimeInterval: 0.5)
        }
        return tabBars.buttons
    }

    /// Le mardi de cette semaine, dans l'agenda.
    func versMardi() {
        var calendrier = Calendar(identifier: .iso8601)
        calendrier.timeZone = TimeZone(identifier: "Europe/Paris")!
        let lundi = calendrier.dateInterval(of: .weekOfYear, for: Date())!.start
        let mardi = calendrier.date(byAdding: .day, value: 1, to: lundi)!
        let numero = calendrier.component(.day, from: mardi)
        buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "mardi \(numero == 1 ? "1er" : "\(numero)") ")).firstMatch.tap()
    }

    /// Touche un onglet et attend son écran (identifiant d'accessibilité `ecran-…`).
    func ouvrir(_ onglet: String, _ ecran: String) {
        var bouton = onglets.matching(NSPredicate(format: "label == %@", onglet)).firstMatch
        if !bouton.waitForExistence(timeout: 5) {
            // Réduite au défilement, la barre ne montre que l'onglet choisi : remonter la rend entière.
            swipeDown()
            bouton = onglets.matching(NSPredicate(format: "label == %@", onglet)).firstMatch
        }
        XCTAssertTrue(bouton.waitForExistence(timeout: 10), "l'onglet « \(onglet) » manque")
        bouton.tap()
        let affiche = descendants(matching: .any).matching(identifier: ecran).firstMatch
        XCTAssertTrue(affiche.waitForExistence(timeout: 10), "l'écran « \(onglet) » (\(ecran)) ne s'affiche pas")
    }

    /// Le bouton du haut, à gauche : retour, ou fermeture d'une feuille. L'iPhone Duo replié le met dans la colonne de droite,
    /// hors de la barre du titre.
    func boutonDuHaut(_ titre: String? = nil) -> XCUIElement {
        let connu = buttons.matching(NSPredicate(format: "identifier == 'BackButton' OR label IN {'Fermer', 'Annuler', 'Retour'}")).firstMatch
        return connu.exists ? connu : (titre.map { navigationBars[$0] } ?? navigationBars.firstMatch).buttons.firstMatch
    }

    func fermer(_ feuille: String) { boutonDuHaut(feuille).tap() }

    /// La première photo du sélecteur du système, puis son « ✓ » : son nom change d'un iOS à l'autre, il est en haut à droite.
    func choisirUnePhoto() {
        let image = images.matching(NSPredicate(format: "identifier == 'PXGGridLayout-Info'")).firstMatch
        XCTAssertTrue(image.waitForExistence(timeout: 20), "la photothèque ne s'ouvre pas")
        image.tap()
        // Le « ✓ » met parfois du temps à répondre : on le touche jusqu'à ce que la photothèque se ferme.
        for _ in 0..<8 {
            Thread.sleep(forTimeInterval: 1.5)
            guard image.exists else { return }
            let valider = buttons.allElementsBoundByIndex.filter { $0.isHittable && $0.frame.minY < 200 }.max { $0.frame.maxX < $1.frame.maxX }
            // Fermée pendant la recherche du bouton : on toucherait l'écran d'en dessous.
            guard image.exists else { return }
            if let valider, valider.frame.maxX > frame.width * 0.85 {
                valider.tap()
            } else {
                coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.155)).tap()
            }
        }
        XCTAssertFalse(image.exists, "la photothèque reste ouverte")
    }

    /// La ligne d'une tâche : un seul élément, dont le libellé commence par le titre.
    func tache(_ debut: String) -> XCUIElement {
        buttons.matching(NSPredicate(format: "label BEGINSWITH %@", debut)).firstMatch
    }
}
