import SwiftUI

/// Glisser un message vers la droite y répond. Propre à iOS 27 : c'est là que `swipeActions` sort de la liste. En dessous,
/// rien ne change : « Répondre » reste dans le menu de l'appui long et dans les actions de VoiceOver. Le geste est celui du
/// système (seuil, retour de la ligne, retour haptique, mouvement réduit) : fabriqué à la main, il se battrait avec le
/// retour par le bord gauche et avec le menu de l'appui long.
struct GlisserPourRepondre: ViewModifier {
    /// Les mêmes conditions que le menu : sans elles, la ligne n'a aucune action.
    let possible: Bool
    let repondre: () -> Void
    @Environment(\.teinte) private var teinte

    func body(content: Content) -> some View {
        if #available(iOS 27.0, *) {
            content.swipeActions(edge: .leading, allowsFullSwipe: true) {
                if possible { Button("Répondre", systemImage: "arrowshape.turn.up.left", action: repondre).tint(teinte) }
            }
        } else {
            content
        }
    }
}

/// À poser sur le fil : une seule ligne ouverte à la fois, et le défilement ou un toucher ailleurs la referme.
struct FilAGlisser: ViewModifier {
    func body(content: Content) -> some View {
        if #available(iOS 27.0, *) {
            content.swipeActionsContainer()
        } else {
            content
        }
    }
}
