import SwiftUI

/// Tient la place d'un écran pas encore écrit : un titre et un état vide du système.
/// Identifiant d'accessibilité `ecran-<titre sans accent ni majuscule>` (`ecran-taches`),
/// comme les vrais écrans : les tests d'interface ne dépendent d'aucun texte.
struct EcranProvisoire: View {
    let titre: String
    let symbole: String

    private var identifiant: String {
        "ecran-" + titre.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: nil)
    }

    var body: some View {
        NavigationStack {
            ContentUnavailableView(titre, systemImage: symbole)
                .background(Jeton.fond)
                .navigationTitle(titre)
                .accessibilityIdentifier(identifiant)
        }
    }
}
