import SwiftUI

extension View {
    /// Un écran entier ouvert en feuille garde le noir et les cartes des autres écrans. Sans ça, le système éclaircit en sombre
    /// tout ce qui est dans une feuille. Les feuilles qu'il ouvre à son tour restent grises : chacune a son niveau.
    func niveauDeBase() -> some View { background { NiveauDeBase().accessibilityHidden(true) } }
}

private struct NiveauDeBase: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> Controleur { Controleur() }
    func updateUIViewController(_ controleur: Controleur, context: Context) {}

    final class Controleur: UIViewController {
        /// Avant la première image, et une fois rattaché : la racine de la feuille est alors connue.
        override func viewWillAppear(_ anime: Bool) {
            super.viewWillAppear(anime)
            var racine: UIViewController = self
            while let parent = racine.parent { racine = parent }
            racine.traitOverrides.userInterfaceLevel = .base
        }
    }
}
