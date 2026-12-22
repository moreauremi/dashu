import SurvolKit
import SwiftUI

/// « Se déconnecter », avec sa confirmation. Pour Plus et Réglages.
struct BoutonDeconnexion: View {
    let session: Session
    @State private var demande = false

    var body: some View {
        Button("Se déconnecter", role: .destructive) { demande = true }
            .foregroundStyle(Jeton.danger)
            .confirmationDialog("Se déconnecter de Survol ?", isPresented: $demande, titleVisibility: .visible) {
                Button("Se déconnecter", role: .destructive) {
                    Task { await session.seDeconnecter() }
                }
                Button("Annuler", role: .cancel) {}
            } message: {
                Text(perdu + suite)
            }
    }

    private var perdu: String {
        (session.resteUnBrouillon() ? "Une note n’est pas encore envoyée : son texte sera perdu. " : "")
            + (session.resteUnMessage() ? "Un message n’est pas encore envoyé : son texte sera perdu. " : "")
            + (session.envois.resteUnFichier ? "Un fichier n’est pas encore envoyé : il sera perdu. " : "")
            + (session.envois.resteUnePhoto ? "La photo d’une note n’est pas encore envoyée : elle sera perdue. " : "")
            + (AjoutsDeTaches.deLApp.vide ? "" : "Une tâche n’est pas encore envoyée : elle sera perdue. ")
    }

    private var suite: String {
        "Tes données sont effacées de cet iPhone, pas de Survol. Safari reste connecté : si tu prêtes ton iPhone, déconnecte-toi aussi du site."
    }
}
