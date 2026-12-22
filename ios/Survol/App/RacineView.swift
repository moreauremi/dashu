import SwiftUI

/// La barre d'onglets du système (verre, réduction au défilement, « Plus » à
/// part). Chaque écran vit dans son dossier ; en attendant eux, `contenu(de:)`
/// rend un écran provisoire. Pour brancher un écran : remplacer la ligne de son
/// onglet ci-dessous par sa vue racine.
struct RacineView: View {
    let session: Session
    @State private var barre = Barre()
    @State private var espaces: EspaceActif

    init(session: Session) {
        self.session = session
        _espaces = State(initialValue: EspaceActif(session: session))
    }

    var body: some View {
        TabView(selection: $barre.selection) {
            ForEach(barre.onglets) { onglet in
                Tab(onglet.titre, systemImage: onglet.symbole, value: onglet) {
                    contenu(de: onglet)
                }
            }
        }
        .tabBarMinimizeBehavior(.onScrollDown)
        .task(id: session.reveils) { await espaces.charger() }
    }

    @ViewBuilder
    private func contenu(de onglet: Onglet) -> some View {
        switch onglet {
        case .taches:
            EcranTaches(session: session, espaces: espaces)
        case .agenda:
            EcranAgenda(session: session, espaces: espaces)
        case .plus:
            EcranPlus(session: session, espaces: espaces)
        case .fichiers:
            EcranFichiers(session: session, espaces: espaces)
        case .accueil, .notes:
            EcranProvisoire(titre: onglet.titre, symbole: onglet.symbole)
        }
    }
}

#Preview {
    RacineView(session: .ouvrir())
}
