import SwiftUI

/// « Hors connexion » : un bandeau de verre discret, jamais une alerte
/// (DESIGN.md § 5.4). À poser sous la barre d'outils.
struct BandeauHorsLigne: View {
    var body: some View {
        Label("Hors connexion. Tu vois la dernière version.", systemImage: "wifi.slash")
            .font(.footnote)
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .modifier(VerreLisible(forme: .capsule))
            .accessibilityElement(children: .combine)
    }
}

#Preview {
    BandeauHorsLigne()
}
