import SwiftUI

/// Une recherche sans résultat. Comme `ContentUnavailableView.search`, dont le texte vouvoie.
struct AucunResultat: View {
    let texte: String

    var body: some View {
        ContentUnavailableView {
            Label("Aucun résultat pour « \(texte) »", systemImage: "magnifyingglass")
        } description: {
            Text("Vérifie l’orthographe ou essaie un autre mot.").foregroundStyle(Jeton.texte2)
        }
    }
}
