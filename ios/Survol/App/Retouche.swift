import SwiftUI
import UIKit

/// Toucher l'onglet où l'on est déjà : le système revient à la racine de la pile ; à la racine, la liste remonte.
extension EnvironmentValues {
    /// Combien de fois l'onglet de cet écran a été retouché.
    @Entry var retouches = 0
}

extension View {
    /// Pour un écran qui a mieux à faire que remonter : l'agenda revient à aujourd'hui.
    func surRetouche(_ action: @escaping () -> Void) -> some View { modifier(SurRetouche(action: action)) }
}

private struct SurRetouche: ViewModifier {
    let action: () -> Void
    @Environment(\.retouches) private var retouches

    func body(content: Content) -> some View {
        content.onChange(of: retouches) { action() }
    }
}

/// Remonte la liste de l'écran visible, comme un toucher sur la barre d'état. SwiftUI n'a pas de geste commun aux `List`,
/// aux `ScrollView` et aux grands titres ; `UIScrollView`, dessous, les a tous.
@MainActor
enum Remontee {
    static func faire() {
        let fenetres = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }
        guard let fenetre = fenetres.first, let liste = listes(dans: fenetre).max(by: { aire($0) < aire($1) }) else { return }
        let pile = pile(de: liste)
        // Une page ouverte par-dessus : le système la referme, on ne touche à rien.
        guard pile?.viewControllers.count ?? 1 == 1 else { return }
        let haut = -liste.adjustedContentInset.top
        guard liste.contentOffset.y > haut + 1 else { return }
        liste.setContentOffset(CGPoint(x: liste.contentOffset.x, y: haut - grandTitreReplie(pile)), animated: true)
    }

    /// Les défilements verticaux à l'écran.
    static func listes(dans vue: UIView) -> [UIScrollView] {
        guard !vue.isHidden, vue.alpha > 0 else { return [] }
        if let liste = vue as? UIScrollView, liste.contentSize.height > liste.bounds.height, !liste.isPagingEnabled { return [liste] }
        return vue.subviews.flatMap { listes(dans: $0) }
    }

    private static func aire(_ vue: UIView) -> CGFloat { vue.bounds.width * vue.bounds.height }

    private static func pile(de vue: UIView) -> UINavigationController? {
        sequence(first: vue as UIResponder, next: { $0.next }).lazy.compactMap { $0 as? UINavigationController }.first
    }

    /// Ce que le grand titre reprend en se dépliant : sans lui, la liste s'arrêterait titre replié.
    private static func grandTitreReplie(_ pile: UINavigationController?) -> CGFloat {
        guard let pile, pile.navigationBar.prefersLargeTitles, pile.topViewController?.navigationItem.largeTitleDisplayMode != .never,
              pile.navigationBar.bounds.height < 60 else { return 0 }
        return 52
    }
}
