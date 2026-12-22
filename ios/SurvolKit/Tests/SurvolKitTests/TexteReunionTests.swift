import Foundation
import Testing
@testable import SurvolKit

@Suite struct TexteReunionTests {
    func p(_ debut: Double, _ fin: Double, _ texte: String) -> Passage { Passage(debut: debut, fin: fin, texte: texte) }

    @Test func leProvisoireSeRemplaceEtLeDefinitifSAjoute() {
        var t = TexteReunion()
        t.recevoir(p(0, 1, "Bonjour"), definitif: false)
        t.recevoir(p(0, 2, "Bonjour à tous"), definitif: false)
        #expect(t.passages.isEmpty)
        #expect(t.provisoire?.texte == "Bonjour à tous")
        t.recevoir(p(0, 2, " Bonjour à tous. "), definitif: true)
        #expect(t.passages.map(\.texte) == ["Bonjour à tous."], "ni doublé, ni bordé d'espaces")
        #expect(t.provisoire == nil)
        t.recevoir(p(2, 3, "  "), definitif: true)
        #expect(t.passages.count == 1, "un silence n'est pas un passage")
        #expect(t.duree == 2)
    }

    @Test func lArretGardeLeProvisoire() {
        var t = TexteReunion()
        #expect(t.figer() == nil)
        t.recevoir(p(0, 2, "Une phrase"), definitif: false)
        #expect(t.figer() == p(0, 2, "Une phrase"))
        #expect(t.passages.count == 1 && t.provisoire == nil)
    }

    @Test func leFichierSeRelitApresUnArretBrutal() {
        var fichier = TexteReunion.ligne(p(0, 2, "Première."), definitif: true)
        fichier += TexteReunion.ligne(p(2, 3, "Deux"), definitif: false)
        fichier += TexteReunion.ligne(p(2, 4, "Deuxième.\nAvec un retour."), definitif: true)
        fichier += TexteReunion.ligne(p(4, 5, "En cours"), definitif: false)
        var relu = TexteReunion(fichier: fichier)
        #expect(relu.passages.map(\.texte) == ["Première.", "Deuxième.\nAvec un retour."])
        #expect(relu.provisoire?.texte == "En cours")

        // Coupé au milieu de la dernière ligne, puis repris sur une ligne neuve.
        fichier.removeLast(6)
        fichier += [0x0A]
        fichier += TexteReunion.ligne(p(5, 6, "La suite."), definitif: true)
        relu = TexteReunion(fichier: fichier)
        #expect(relu.passages.map(\.texte) == ["Première.", "Deuxième.\nAvec un retour.", "La suite."])
        #expect(TexteReunion(fichier: Data()).vide)
    }

    @Test func laFinSeCoupeEntreDeuxPassages() {
        var t = TexteReunion()
        #expect(t.fin(max: 100).texte == "")
        for (i, texte) in ["Un deux.", "Trois quatre.", "Cinq six."].enumerated() {
            t.recevoir(p(Double(i), Double(i + 1), texte), definitif: true)
        }
        #expect(t.fin(max: 1000) == ("Un deux.\nTrois quatre.\nCinq six.", true))
        #expect(t.fin(max: 25) == ("Trois quatre.\nCinq six.", false))
        #expect(t.fin(max: 6) == ("six.", false), "un passage trop long perd son début, pas une moitié de mot")
        for max in 1...40 { #expect(t.fin(max: max).texte.count <= max) }
    }
}
