import SwiftUI

/// Le nom de l'app, et rien d'autre (sélecteur d'apps : `Rideau` ; trousseau fermé : `Porte`).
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
