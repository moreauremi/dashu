import SwiftUI

extension View {
    /// La recherche d'un écran racine : une loupe en haut à gauche, la même partout, qui se déplie en champ sur place.
    /// La droite reste à l'espace. Pas sur un écran poussé : la gauche y est à la flèche de retour.
    func loupe(_ texte: Binding<String>, ouverte: Binding<Bool>, invite: String) -> some View {
        modifier(Loupe(texte: texte, ouverte: ouverte, invite: invite))
    }
}

private struct Loupe: ViewModifier {
    @Binding var texte: String
    @Binding var ouverte: Bool
    let invite: String
    @State private var duoReplie = false

    func body(content: Content) -> some View {
        content
            .toolbar {
                // Fermée, à gauche ; ouverte, sur toute la largeur : à gauche, le système ne lui en donne que la moitié.
                // Replié, le Duo range la loupe avec ses onglets, sur le côté : lui dire où la mettre y ouvre une recherche
                // sans champ.
                if !duoReplie { DefaultToolbarItem(kind: .search, placement: ouverte ? .principal : .topBarLeading) }
            }
            .searchable(text: $texte, isPresented: $ouverte, prompt: invite)
            .searchToolbarBehavior(.minimize)
            .onGeometryChange(for: Bool.self) { zone in
                let largeur = zone.size.width + zone.safeAreaInsets.leading + zone.safeAreaInsets.trailing
                let hauteur = zone.size.height + zone.safeAreaInsets.top + zone.safeAreaInsets.bottom
                return largeur < 500 && largeur > hauteur * 0.6
            } action: { duoReplie = $0 }
    }
}
