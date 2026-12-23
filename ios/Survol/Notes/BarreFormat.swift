import SwiftUI

/// La barre de mise en forme et, au-dessus, le menu « / » quand il est ouvert. Ensemble dans la marge du bas : la page
/// se raccourcit d'autant, et la ligne en cours reste visible.
struct PiedDeLEditeur: View {
    let editeur: EditeurWeb
    let photos: PhotosDeNote
    @Namespace private var verre
    @Environment(\.accessibilityReduceMotion) private var sansMouvement

    var body: some View {
        GlassEffectContainer(spacing: 8) {
            VStack(spacing: 8) {
                if let menu = editeur.menu {
                    PanneauBlocs(menu: menu, choisir: editeur.choisir, fermer: editeur.fermerLeMenu)
                        .glassEffectID("menu", in: verre)
                        .padding(.horizontal)
                        .transition(.opacity)
                }
                BarreFormat(editeur: editeur, photos: photos).glassEffectID("barre", in: verre)
            }
        }
        .animation(sansMouvement ? nil : .smooth(duration: 0.25), value: editeur.menu == nil)
    }
}

/// La barre de mise en forme, en verre, posée au-dessus du clavier : les commandes de l'éditeur du site.
struct BarreFormat: View {
    let editeur: EditeurWeb
    let photos: PhotosDeNote

    var body: some View {
        HStack(spacing: 8) {
            if editeur.peutOuvrirLeMenu { boutonBlocs }
            if photos.possible { MenuPhoto(photos: photos) }
            ScrollView(.horizontal) {
                HStack(spacing: 2) {
                    ForEach(Format.allCases) { format in
                        let actif = editeur.actifs.contains(format)
                        bouton(format.nom, format.symbole) { editeur.format(format) }
                            .foregroundStyle(actif ? AnyShapeStyle(.tint) : AnyShapeStyle(Jeton.texte))
                            .accessibilityAddTraits(actif ? .isSelected : [])
                    }
                }
            }
            .scrollIndicators(.hidden)
            Divider().frame(height: 24)
            bouton("Annuler", "arrow.uturn.backward") { editeur.annuler() }.disabled(!editeur.annulable)
            bouton("Rétablir", "arrow.uturn.forward") { editeur.retablir() }.disabled(!editeur.retablissable)
        }
        .buttonStyle(.plain)
        // Comme les barres du système : au-delà, un appui long montre le bouton en grand.
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .disabled(editeur.phase != .prete || editeur.fige)
        .padding(.horizontal, 12)
        .glassEffect(.regular, in: .capsule)
        .padding(.horizontal)
        .padding(.bottom, 8)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Mise en forme")
    }

    /// Le menu des blocs sans taper « / » : tableau, citation, titre 2… Rouvert, il se referme.
    private var boutonBlocs: some View {
        let ouvert = editeur.menu != nil
        return bouton("Ajouter un bloc", "plus") { if ouvert { editeur.fermerLeMenu() } else { editeur.ouvrirLeMenu() } }
            .foregroundStyle(ouvert ? AnyShapeStyle(.tint) : AnyShapeStyle(Jeton.texte))
            .accessibilityAddTraits(ouvert ? .isSelected : [])
    }

    private func bouton(_ nom: String, _ symbole: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbole)
                .font(.body)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(.rect)
        }
        .accessibilityLabel(nom)
        .accessibilityShowsLargeContentViewer { Label(nom, systemImage: symbole) }
    }
}
