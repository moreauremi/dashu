import SwiftUI

/// La barre d'onglets du système (verre, réduction au défilement, « Plus » à
/// part). Chaque écran vit dans son dossier ; en attendant eux, `contenu(de:)`
/// rend un écran provisoire. Pour brancher un écran : remplacer la ligne de son
/// onglet ci-dessous par sa vue racine.
struct RacineView: View {
    @State private var barre = Barre()

    var body: some View {
        TabView(selection: $barre.selection) {
            ForEach(barre.onglets) { onglet in
                Tab(onglet.titre, systemImage: onglet.symbole, value: onglet) {
                    contenu(de: onglet)
                }
            }
        }
        .tabBarMinimizeBehavior(.onScrollDown)
    }

    @ViewBuilder
    private func contenu(de onglet: Onglet) -> some View {
        switch onglet {
        case .accueil, .taches, .notes, .fichiers, .agenda, .plus:
            EcranProvisoire(titre: onglet.titre, symbole: onglet.symbole)
        }
    }
}

#Preview {
    RacineView()
}
