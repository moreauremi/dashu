import SwiftUI
import Testing
import UIKit

@testable import Survol

/// L'accent de l'app dans un espace : sa couleur, lisible en clair comme en sombre.
@MainActor
struct CouleurEspaceTests {
    @Test(arguments: EcranCouleur.choix.map(\.cle))
    func lAccentSeLit(_ cle: String) throws {
        let couleur = UIColor(try #require(CouleurEspace.accent(cle)))
        for style in [UIUserInterfaceStyle.light, .dark] {
            let traits = UITraitCollection(userInterfaceStyle: style)
            for fond in ["fond", "carte", "feuille", "carteFeuille"] {
                let derriere = try #require(UIColor(named: fond)).resolvedColor(with: traits)
                #expect(contraste(couleur.resolvedColor(with: traits), derriere) >= 4.5, "\(cle) sur \(fond)")
            }
            let texte = try #require(UIColor(named: "accentTexte")).resolvedColor(with: traits)
            #expect(contraste(texte, couleur.resolvedColor(with: traits)) >= 4.5, "le texte d'un bouton plein, \(cle)")
        }
    }

    @Test func sansCouleurConnueLAppGardeSonBleu() {
        #expect(CouleurEspace.accent(nil) == nil)
        #expect(CouleurEspace.accent("inconnue") == nil)
    }

    /// Le rapport de contraste de WCAG.
    private func contraste(_ a: UIColor, _ b: UIColor) -> CGFloat {
        func luminance(_ couleur: UIColor) -> CGFloat {
            var (r, v, bleu) = (CGFloat.zero, CGFloat.zero, CGFloat.zero)
            couleur.getRed(&r, green: &v, blue: &bleu, alpha: nil)
            func lineaire(_ c: CGFloat) -> CGFloat { c <= 0.03928 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4) }
            return 0.2126 * lineaire(r) + 0.7152 * lineaire(v) + 0.0722 * lineaire(bleu)
        }
        let (haut, bas) = (max(luminance(a), luminance(b)), min(luminance(a), luminance(b)))
        return (haut + 0.05) / (bas + 0.05)
    }
}
