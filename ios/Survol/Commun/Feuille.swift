import SwiftUI

extension View {
    /// Le fond d'une feuille, le même partout : à poser sur sa liste ou son formulaire.
    func fondDeFeuille() -> some View {
        scrollContentBackground(.hidden)
            .background(Jeton.feuille)
            .presentationBackground(Jeton.feuille)
    }
}

/// Le verre de ce qui se lit par-dessus une liste (avis, bandeau) : assez opaque pour que rien ne passe au
/// travers du texte, et plein quand on réduit la transparence.
struct VerreLisible<Forme: Shape>: ViewModifier {
    let forme: Forme
    @Environment(\.accessibilityReduceTransparency) private var opaque

    func body(content: Content) -> some View {
        if opaque {
            content.background(Jeton.carte, in: forme).shadow(color: .black.opacity(0.15), radius: 12, y: 4)
        } else {
            content
                .background(Jeton.carte.opacity(0.92), in: forme)
                .glassEffect(.regular, in: forme)
        }
    }
}
