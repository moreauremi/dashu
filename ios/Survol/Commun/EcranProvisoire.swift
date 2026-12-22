import SwiftUI

/// Tient la place d'un écran pas encore écrit : un titre et un état vide du système.
struct EcranProvisoire: View {
    let titre: String
    let symbole: String

    var body: some View {
        NavigationStack {
            ContentUnavailableView(titre, systemImage: symbole)
                .navigationTitle(titre)
        }
    }
}
