import SwiftUI

extension View {
    /// Exigence 23 : dans le sélecteur d'apps, aucune note ni tâche ne reste
    /// visible. Dès que la scène n'est plus active, un écran neutre la recouvre.
    func ecranNeutreHorsActif() -> some View {
        modifier(EcranNeutreHorsActif())
    }
}

private struct EcranNeutreHorsActif: ViewModifier {
    @Environment(\.scenePhase) private var phase

    func body(content: Content) -> some View {
        content.overlay {
            if phase != .active {
                EcranNeutre()
            }
        }
    }
}

/// Le nom de l'app, et rien d'autre.
struct EcranNeutre: View {
    var body: some View {
        ZStack {
            Jeton.fond.ignoresSafeArea()
            Text("Survol")
                .font(.largeTitle.weight(.semibold))
                .foregroundStyle(Jeton.texte)
        }
    }
}
