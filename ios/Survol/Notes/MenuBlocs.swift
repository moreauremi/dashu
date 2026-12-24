import SwiftUI

/// Le menu « / » de l'éditeur, dessiné par l'app. La page garde la logique : elle ouvre, filtre et ferme ; l'app montre, et
/// lui rend l'identifiant choisi (`frontend/editor/pont.js`).
struct MenuBlocs: Equatable, Sendable {
    struct Choix: Equatable, Identifiable, Sendable {
        let id: String
        let titre: String
        let detail: String
        /// Un nom de `static/icons.svg`.
        let icone: String
        let groupe: String

        var symbole: String { Self.symboles[icone] ?? "plus" }

        static let symboles = [
            "b-text": "text.alignleft", "b-h1": "1.square", "b-h2": "2.square", "b-h3": "3.square",
            "b-list": "list.bullet", "b-olist": "list.number", "tasks": "checklist", "b-table": "tablecells", "b-quote": "text.quote",
            "b-hr": "minus", "code": "chevron.left.forwardslash.chevron.right", "link": "link", "image": "photo", "paperclip": "paperclip",
            "calendar": "calendar",
        ]
    }

    let requete: String
    let choix: [Choix]

    var annonce: String {
        switch choix.count {
        case 0: "Aucun bloc ne correspond"
        case 1: "Menu des blocs, 1 choix"
        default: "Menu des blocs, \(choix.count) choix"
        }
    }
}

/// Au-dessus de la barre de format, même largeur. Rien ici ne prend le focus : on continue d'écrire dans la page pour filtrer.
struct PanneauBlocs: View {
    let menu: MenuBlocs
    let choisir: (String) -> Void
    let fermer: () -> Void
    @Environment(\.verticalSizeClass) private var hauteur
    @ScaledMetric(relativeTo: .body) private var ligne: CGFloat = 52
    @ScaledMetric(relativeTo: .body) private var icone: CGFloat = 28
    @State private var contenu: CGFloat = 0

    var body: some View {
        Group {
            if menu.choix.isEmpty {
                Text("Aucun bloc ne correspond")
                    .font(.subheadline)
                    .foregroundStyle(Jeton.texte2)
                    .padding(16)
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                liste
            }
        }
        .modifier(VerreLisible(forme: .rect(cornerRadius: 24)))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Menu des blocs")
        .accessibilityAction(.escape, fermer)
        .onAppear { annoncer(menu) }
        .onChange(of: menu) { _, menu in annoncer(menu) }
    }

    private var liste: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(menu.choix.enumerated()), id: \.element.id) { rang, choix in
                    // Les groupes ne servent qu'à la liste entière, comme sur le site.
                    if menu.requete.isEmpty, rang == 0 || menu.choix[rang - 1].groupe != choix.groupe, !choix.groupe.isEmpty {
                        Text(choix.groupe)
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(Jeton.texte2)
                            .padding(.horizontal, 12)
                            .padding(.top, rang == 0 ? 4 : 12)
                            .padding(.bottom, 4)
                            .accessibilityAddTraits(.isHeader)
                    }
                    bouton(choix, premier: rang == 0)
                }
            }
            .padding(8)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contenu = $0 }
        }
        // Une nouvelle recherche repart du premier choix.
        .id(menu.requete)
        .scrollBounceBehavior(.basedOnSize)
        .scrollDismissesKeyboard(.never)
        .frame(height: min(max(contenu, ligne), plafond))
    }

    /// Quatre lignes et le début de la suivante : on voit que la liste continue. Couché, le clavier ne laisse la place que d'une.
    private var plafond: CGFloat { hauteur == .compact ? 72 : min(ligne * 4.9, 260) }

    private func bouton(_ choix: MenuBlocs.Choix, premier: Bool) -> some View {
        Button { choisir(choix.id) } label: {
            HStack(spacing: 12) {
                Image(systemName: choix.symbole)
                    .foregroundStyle(premier ? AnyShapeStyle(.tint) : AnyShapeStyle(Jeton.texte2))
                    .frame(width: icone)
                VStack(alignment: .leading, spacing: 1) {
                    Text(choix.titre).foregroundStyle(Jeton.texte)
                    if !choix.detail.isEmpty { Text(choix.detail).font(.footnote).foregroundStyle(Jeton.texte2) }
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .frame(minHeight: 48)
            // Celui qu'Entrée applique.
            .background(premier ? AnyShapeStyle(TintShapeStyle().opacity(0.14)) : AnyShapeStyle(.clear), in: .rect(cornerRadius: 16))
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(choix.titre)
        .accessibilityValue(choix.detail)
        .accessibilityHint(premier ? "Entrée l’applique aussi" : "")
    }

    private func annoncer(_ menu: MenuBlocs) { AccessibilityNotification.Announcement(menu.annonce).post() }
}
