import SwiftUI

/// « Se déconnecter », avec sa confirmation. Pour Plus et Réglages.
struct BoutonDeconnexion: View {
    let session: Session
    @State private var demande = false

    var body: some View {
        Button("Se déconnecter", role: .destructive) { demande = true }
            .confirmationDialog("Se déconnecter de Survol ?", isPresented: $demande, titleVisibility: .visible) {
                Button("Se déconnecter", role: .destructive) {
                    Task { await session.seDeconnecter() }
                }
                Button("Annuler", role: .cancel) {}
            } message: {
                Text(session.resteUnBrouillon() ? "Une note n’est pas encore envoyée : son texte sera perdu. \(suite)" : suite)
            }
    }

    private var suite: String {
        "Tes données sont effacées de cet iPhone, pas de Survol. Safari reste connecté : si tu prêtes ton iPhone, déconnecte-toi aussi du site."
    }
}
