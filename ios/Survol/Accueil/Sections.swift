import SurvolKit
import SwiftUI

/// Le titre d'une section et, à droite, une précision ; l'un sous l'autre quand la place manque.
struct EnTete: View {
    let titre: String
    var detail: String?

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .firstTextBaseline) {
                nom
                Spacer(minLength: 12)
                precision
            }
            VStack(alignment: .leading) {
                nom
                precision
            }
        }
        .textCase(nil)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }

    private var nom: some View {
        Text(titre).font(.title3.weight(.semibold)).foregroundStyle(Jeton.texte)
    }

    @ViewBuilder
    private var precision: some View {
        if let detail { Text(detail).font(.subheadline).monospacedDigit().foregroundStyle(Jeton.texte2) }
    }
}

/// Une phrase à la place d'un contenu : rien à faire, pas de cours.
struct LigneCalme: View {
    let texte: String

    init(_ texte: String) { self.texte = texte }

    var body: some View {
        Text(texte)
            .foregroundStyle(Jeton.texte2)
            .listRowBackground(Jeton.carte)
    }
}

struct LigneEchec: View {
    let erreur: ErreurSurvol
    let reessayer: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(erreur.phrase).foregroundStyle(Jeton.texte2)
            Button("Réessayer", action: reessayer)
                .buttonStyle(.borderless)
                .frame(minHeight: 44)
        }
        .listRowBackground(Jeton.carte)
    }
}

/// Le premier chargement : la forme des lignes, après un court délai pour ne pas clignoter.
struct Fantomes: View {
    let nombre: Int

    var body: some View {
        ForEach(0..<nombre, id: \.self) { rang in
            VStack(alignment: .leading, spacing: 6) {
                Text("Un titre en cours d’arrivée").font(.headline)
                Text("aujourd’hui · 17:00").font(.footnote)
            }
            .padding(.vertical, 6)
            .redacted(reason: .placeholder)
            .modifier(ApresUnDelai(millisecondes: 150))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Chargement")
            .accessibilityHidden(rang > 0)
            .listRowBackground(Jeton.carte)
        }
    }
}

/// N'apparaît que si l'attente dure.
struct ApresUnDelai: ViewModifier {
    let millisecondes: Int
    @State private var visible = false

    func body(content: Content) -> some View {
        content
            .opacity(visible ? 1 : 0)
            .task {
                try? await Task.sleep(for: .milliseconds(millisecondes))
                visible = true
            }
    }
}
