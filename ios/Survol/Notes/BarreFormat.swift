import SwiftUI

/// La barre de mise en forme, en verre, posée au-dessus du clavier : les commandes de l'éditeur du site.
struct BarreFormat: View {
    let editeur: EditeurWeb
    let photos: PhotosDeNote

    var body: some View {
        HStack(spacing: 8) {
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
        .disabled(editeur.phase != .prete || editeur.fige)
        .padding(.horizontal, 12)
        .glassEffect(.regular, in: .capsule)
        .padding(.horizontal)
        .padding(.bottom, 8)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Mise en forme")
    }

    private func bouton(_ nom: String, _ symbole: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbole)
                .font(.body)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(.rect)
        }
        .accessibilityLabel(nom)
    }
}
