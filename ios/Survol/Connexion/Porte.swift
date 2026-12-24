import Network
import SurvolKit
import SwiftUI

/// L'entrée de l'app : la connexion, ou la barre d'onglets. Changer de compte recrée toute la barre,
/// donc aucun écran ne garde les données du compte précédent.
struct Porte: View {
    @State private var session = Session.partagee
    /// L'app est passée par l'arrière-plan (« background », puis « inactive », puis « active »).
    @State private var revient = false
    @Environment(\.scenePhase) private var phase

    var body: some View {
        // Un `ZStack` : l'écran qui part et celui qui arrive se fondent l'un dans l'autre.
        ZStack {
            switch session.etat {
            case .connectee: Connectee(session: session).transition(.opacity)
            case .deconnectee: EcranConnexion(session: session).transition(.opacity)
            case .illisible: EcranVerrouille(relire: session.relire).transition(.opacity)
            }
        }
        .animation(.smooth, value: session.etat)
        .task {
            var avant: NWPath?
            for await chemin in NWPathMonitor() {
                // Au lancement, les écrans se chargent seuls : tout redemander les ferait sauter. Ensuite, une coupure ou un
                // autre réseau (du Wi-Fi à la 5G) a pu perdre leurs demandes.
                let change = avant.map {
                    $0.status != .satisfied || $0.availableInterfaces.first?.type != chemin.availableInterfaces.first?.type
                } ?? false
                avant = chemin
                if chemin.status == .satisfied { await session.reveiller(recharger: change) }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.protectedDataDidBecomeAvailableNotification)) { _ in
            session.relire()
        }
        .onChange(of: session.etat, initial: true) { _, etat in
            guard etat == .deconnectee else { return }
            Systeme.effacer()
            AjoutsDeTaches.deLApp.fermer()
            session.envois.oublier()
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

/// À part : `Porte` se redessine à chaque passage en arrière-plan, et `RacineView` lit la copie de l'iPhone à sa création.
private struct Connectee: View {
    let session: Session
    var body: some View { RacineView(session: session).suiviDuSysteme(session) }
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
