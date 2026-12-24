import SwiftUI

/// L'accent de l'app, celui de l'espace où l'on est : boutons, liens, cases, sélections. `RacineView` le pose une fois, et tout
/// en hérite, feuilles comprises. Dans un écran : `.tint` comme style, ou `teinte` là où il faut une `Color`. Jamais
/// `Color.accentColor`, qui reste le bleu de Survol (connexion, couleur inconnue).
extension EnvironmentValues {
    @Entry var teinte: Color = .accentColor
}

extension View {
    /// Le fondu ne touche que la teinte : rien ne se recrée quand on change d'espace.
    func teinteDeLEspace(_ couleur: String?) -> some View {
        let teinte = CouleurEspace.accent(couleur) ?? .accentColor
        return animation(.smooth) { $0.tint(teinte) }.environment(\.teinte, teinte)
    }
}

/// Le bouton principal, plein de la teinte. En sombre les teintes sont claires : le blanc du système n'y serait pas lisible.
struct BoutonPlein: PrimitiveButtonStyle {
    func makeBody(configuration: Configuration) -> some View { Corps(configuration: configuration) }

    private struct Corps: View {
        let configuration: Configuration
        @Environment(\.isEnabled) private var actif

        var body: some View {
            Button(role: configuration.role, action: configuration.trigger) {
                configuration.label.foregroundStyle(actif ? AnyShapeStyle(Jeton.accentTexte) : AnyShapeStyle(.secondary))
            }
            .buttonStyle(.glassProminent)
        }
    }
}

extension PrimitiveButtonStyle where Self == BoutonPlein {
    static var plein: BoutonPlein { BoutonPlein() }
}
