import SwiftUI

/// Toucher l'onglet où l'on est déjà : le système revient à la racine de la pile ; à la racine, il remonte la liste.
extension EnvironmentValues {
    /// Combien de fois l'onglet de cet écran a été retouché.
    @Entry var retouches = 0
}

extension View {
    /// Pour un écran qui a mieux à faire que remonter : l'agenda revient à aujourd'hui.
    func surRetouche(_ action: @escaping () -> Void) -> some View { modifier(SurRetouche(action: action)) }
}

private struct SurRetouche: ViewModifier {
    let action: () -> Void
    @Environment(\.retouches) private var retouches

    func body(content: Content) -> some View {
        content.onChange(of: retouches) { action() }
    }
}
