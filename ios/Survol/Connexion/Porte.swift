import Network
import SwiftUI

/// L'entrée de l'app : la connexion, ou la barre d'onglets. Changer de compte recrée toute la barre,
/// donc aucun écran ne garde les données du compte précédent.
struct Porte: View {
    @State private var session = Session.partagee
    /// L'app est passée par l'arrière-plan (« background », puis « inactive », puis « active »).
    @State private var revient = false
    @Environment(\.scenePhase) private var phase

    var body: some View {
        Group {
            switch session.etat {
            case .connectee: RacineView(session: session).suiviDuSysteme(session)
            case .deconnectee: EcranConnexion(session: session)
            case .illisible: EcranVerrouille(relire: session.relire)
            }
        }
        .task {
            for await chemin in NWPathMonitor() where chemin.status == .satisfied {
                await session.reveiller()
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.protectedDataDidBecomeAvailableNotification)) { _ in
            session.relire()
        }
        .onChange(of: session.etat, initial: true) { _, etat in
            if etat == .deconnectee { Systeme.effacer() }
        }
        .onChange(of: phase) { _, phase in
            if phase == .background { revient = true }
            if phase == .active, revient {
                revient = false
                Task { await session.reveiller() }
            }
        }
    }
}

/// Le trousseau ne se lit pas encore : ni les données de quelqu'un, ni l'écran de connexion. Le même écran
/// neutre que dans le sélecteur d'apps ; si rien ne vient, de quoi réessayer.
private struct EcranVerrouille: View {
    let relire: () -> Void
    @State private var attend = true

    var body: some View {
        EcranNeutre()
            .overlay(alignment: .bottom) {
                if !attend {
                    VStack(spacing: 16) {
                        Text("Survol ne peut pas encore lire ta connexion. Déverrouille ton iPhone, puis réessaie.")
                            .font(.subheadline)
                            .foregroundStyle(Jeton.texte2)
                            .multilineTextAlignment(.center)
                        Button("Réessayer", action: relire).buttonStyle(.glass).controlSize(.large)
                    }
                    .padding(32)
                }
            }
            .accessibilityIdentifier("ecran-verrouille")
            .task {
                try? await Task.sleep(for: .seconds(2))
                withAnimation { attend = false }
            }
    }
}
