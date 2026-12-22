import SwiftUI

/// Un message court en bas de l'écran, avec une action au plus : « Tâche terminée · Annuler ».
struct Avis: Identifiable {
    enum Sorte { case fait, echec }

    let id = UUID()
    let texte: String
    var sorte = Sorte.fait
    var action: Action?

    struct Action {
        let titre: String
        let faire: @MainActor () -> Void
    }
}

/// Un avis « fait » s'efface seul ; un échec reste jusqu'à ce qu'on y réponde : rien ne se perd en silence.
struct VueAvis: View {
    @Binding var avis: Avis?
    @Environment(\.accessibilityVoiceOverEnabled) private var voixActive

    var body: some View {
        if let avis {
            HStack(spacing: 12) {
                if avis.sorte == .echec {
                    Image(systemName: "exclamationmark.circle")
                        .foregroundStyle(Jeton.danger)
                        .accessibilityHidden(true)
                }
                Text(avis.texte)
                    .foregroundStyle(Jeton.texte)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if let action = avis.action {
                    Button(action.titre) {
                        self.avis = nil
                        action.faire()
                    }
                    .fontWeight(.semibold)
                    .frame(minHeight: 44)
                }
                if avis.sorte == .echec {
                    Button("Fermer", systemImage: "xmark") { self.avis = nil }
                        .labelStyle(.iconOnly)
                        .foregroundStyle(Jeton.texte2)
                        .frame(minWidth: 44, minHeight: 44)
                }
            }
            .font(.subheadline)
            .padding(.leading, 20)
            .padding(.trailing, 12)
            .padding(.vertical, 4)
            .frame(minHeight: 52)
            .modifier(VerreLisible(forme: .rect(cornerRadius: 26)))
            .frame(maxWidth: 560)
            .padding(.horizontal)
            .padding(.bottom, 8)
            .transition(.move(edge: .bottom).combined(with: .opacity))
            .task(id: avis.id) {
                AccessibilityNotification.Announcement(
                    avis.action.map { "\(avis.texte). \($0.titre) disponible." } ?? avis.texte
                ).post()
                guard avis.sorte == .fait else { return }
                try? await Task.sleep(for: .seconds(voixActive ? 10 : 5))
                if !Task.isCancelled { withAnimation { self.avis = nil } }
            }
        }
    }
}

/// Le bouton rond « + » en verre, au-dessus de la barre d'onglets.
struct BoutonPlus: View {
    let titre: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: "plus")
                .font(.system(size: 24, weight: .medium))
                .foregroundStyle(.tint)
                .frame(width: 56, height: 56)
                .contentShape(.circle)
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .circle)
        .accessibilityLabel(titre)
    }
}
