import SwiftUI

/// Le titre d'une section et, à droite, une précision ; l'un sous l'autre quand la place manque.
/// Le même dans tous les écrans ; seuls les formulaires en feuille gardent l'en-tête gris du système.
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

extension Section where Parent == EnTete, Content: View, Footer == EmptyView {
    init(entete titre: String, @ViewBuilder content: () -> Content) {
        self.init(content: content, header: { EnTete(titre: titre) })
    }
}
