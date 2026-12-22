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
/// Il porte son mouvement et son retour au doigt : l'écran n'a qu'à le poser.
struct VueAvis: View {
    @Binding var avis: Avis?
    @Environment(\.accessibilityReduceMotion) private var calme

    var body: some View {
        ZStack {
            if let avis {
                Bulletin(avis: avis) { self.avis = nil }
                    // Un nouvel avis arrive, l'ancien s'en va : le texte ne change pas sous les yeux.
                    .id(avis.id)
                    .transition(calme ? .opacity : .move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(.snappy, value: avis?.id)
        .sensoryFeedback(.error, trigger: avis?.id) { _, _ in avis?.sorte == .echec }
    }
}

private struct Bulletin: View {
    let avis: Avis
    let fermer: () -> Void

    @State private var glisse: CGFloat = 0
    /// Sous le doigt, il ne s'efface pas.
    @State private var tenu = false
    @Environment(\.accessibilityVoiceOverEnabled) private var voixActive

    var body: some View {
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
                    fermer()
                    action.faire()
                }
                .fontWeight(.semibold)
                .frame(minHeight: 44)
            }
            if avis.sorte == .echec {
                Button("Fermer", systemImage: "xmark", action: fermer)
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
        // Vers le bas, il suit le doigt et s'en va ; vers le haut, il résiste.
        .offset(y: glisse > 0 ? glisse : glisse / 6)
        .gesture(
            DragGesture(minimumDistance: 8)
                .onChanged { geste in
                    tenu = true
                    glisse = geste.translation.height
                }
                .onEnded { geste in
                    tenu = false
                    if geste.predictedEndTranslation.height > 60 {
                        fermer()
                    } else {
                        withAnimation(.snappy) { glisse = 0 }
                    }
                }
        )
        .accessibilityAction(.escape, fermer)
        .onAppear {
            AccessibilityNotification.Announcement(avis.action.map { "\(avis.texte). \($0.titre) disponible." } ?? avis.texte).post()
        }
        .task(id: tenu) {
            guard avis.sorte == .fait, !tenu else { return }
            try? await Task.sleep(for: .seconds(voixActive ? 10 : 5))
            if !Task.isCancelled { fermer() }
        }
    }
}

/// Le bouton rond « + » en verre, au-dessus de la barre d'onglets.
struct BoutonPlus: View {
    let titre: String
    let action: () -> Void

    var body: some View {
        Button(action: action) { SymbolePlus() }
            .buttonStyle(.plain)
            .glassEffect(.regular.interactive(), in: .circle)
            .accessibilityLabel(titre)
    }
}

/// Le même, quand il y a plusieurs choses à ajouter.
struct MenuPlus<Choix: View>: View {
    let titre: String
    @ViewBuilder let choix: Choix

    var body: some View {
        Menu { choix } label: { SymbolePlus() }
            .buttonStyle(.plain)
            .glassEffect(.regular.interactive(), in: .circle)
            .accessibilityLabel(titre)
    }
}

private struct SymbolePlus: View {
    var body: some View {
        Image(systemName: "plus")
            .font(.system(size: 24, weight: .medium))
            .foregroundStyle(.tint)
            .frame(width: 56, height: 56)
            .contentShape(.circle)
    }
}
