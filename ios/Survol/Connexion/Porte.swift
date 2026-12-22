import Network
import SwiftUI

/// L'entrée de l'app : la connexion, ou la barre d'onglets. Changer de compte recrée toute la barre,
/// donc aucun écran ne garde les données du compte précédent.
struct Porte: View {
    @State private var session = Session.ouvrir()
    /// L'app est passée par l'arrière-plan (« background », puis « inactive », puis « active »).
    @State private var revient = false
    @Environment(\.scenePhase) private var phase

    var body: some View {
        Group {
            switch session.etat {
            case .connectee: RacineView(session: session)
            case .deconnectee: EcranConnexion(session: session)
            }
        }
        .task {
            for await chemin in NWPathMonitor() where chemin.status == .satisfied {
                await session.reveiller()
            }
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
