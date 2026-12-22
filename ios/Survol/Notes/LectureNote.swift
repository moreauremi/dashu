import SurvolKit
import SwiftUI

/// Une note à lire, dessinée par le système : elle s'affiche tout de suite, même hors connexion.
/// Mêmes tailles et mêmes marges que la page de l'éditeur (`static/css/appli-note.css`), pour passer de l'une à l'autre sans saut.
struct LectureNote: View {
    let titre: String
    let blocs: [BlocNote]
    let ouvrirLien: (URL) -> Void
    /// Où en est la lecture : l'éditeur s'ouvre au même endroit.
    @Binding var defilement: CGFloat

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                Text(titre.isEmpty ? "Sans titre" : titre)
                    .font(.title.bold())
                    .foregroundStyle(titre.isEmpty ? Jeton.texte2 : Jeton.texte)
                    .accessibilityAddTraits(.isHeader)
                    .padding(.top, 8)
                    .padding(.bottom, 12)
                ForEach(blocs) { VueBloc(bloc: $0) }
            }
            .textSelection(.enabled)
            .frame(maxWidth: 704, alignment: .leading)
            .frame(maxWidth: .infinity)
            .padding(.horizontal)
            .padding(.bottom, 40)
        }
        .onScrollGeometryChange(for: CGFloat.self) { $0.contentOffset.y } action: { _, y in defilement = y }
        .environment(\.openURL, OpenURLAction { adresse in
            ouvrirLien(adresse)
            return .handled
        })
    }
}

private struct VueBloc: View {
    let bloc: BlocNote

    var body: some View {
        switch bloc.genre {
        case .texte:
            texte.padding(.bottom, 12)
        case .titre(let niveau):
            texte
                .font(niveau == 1 ? .title2.bold() : niveau == 2 ? .title3.bold() : .headline)
                .accessibilityAddTraits(.isHeader)
                .padding(.top, 8)
                .padding(.bottom, 8)
        case .puce(let niveau):
            element(niveau) { Text("•").accessibilityHidden(true) }
        case .numero(let rang, let niveau):
            element(niveau) { Text("\(rang).").monospacedDigit() }
        case .tache(let faite, let niveau):
            element(niveau) {
                Image(systemName: faite ? "checkmark.square.fill" : "square")
                    .foregroundStyle(faite ? AnyShapeStyle(.tint) : AnyShapeStyle(Jeton.texte2))
                    .accessibilityLabel(faite ? "Fait" : "À faire")
            }
            .foregroundStyle(faite ? Jeton.texte2 : Jeton.texte)
        case .citation:
            texte
                .foregroundStyle(Jeton.texte2)
                .padding(.leading, 14)
                .overlay(alignment: .leading) { Capsule().fill(Jeton.separateur).frame(width: 3) }
                .padding(.bottom, 12)
        case .code:
            texte
                .font(.callout.monospaced())
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Jeton.carte, in: .rect(cornerRadius: 10))
                .padding(.bottom, 12)
        case .separateur:
            Divider().padding(.vertical, 12)
        case .ligne(let cellules, let entete):
            VStack(spacing: 0) {
                HStack(alignment: .top, spacing: 12) {
                    ForEach(cellules.indices, id: \.self) { rang in
                        Text(cellules[rang])
                            .fontWeight(entete ? .semibold : nil)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                .padding(.vertical, 8)
                Divider()
            }
            .accessibilityElement(children: .combine)
        case .image(let description):
            Label(description.isEmpty ? "Image" : description, systemImage: "photo")
                .font(.callout)
                .foregroundStyle(Jeton.texte2)
                .accessibilityLabel(description.isEmpty ? "Image" : "Image : \(description)")
                .padding(.bottom, 12)
        }
    }

    private var texte: some View {
        Text(bloc.texte).frame(maxWidth: .infinity, alignment: .leading)
    }

    private func element(_ niveau: Int, @ViewBuilder marque: () -> some View) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            marque()
            texte
        }
        .padding(.leading, CGFloat(niveau - 1) * 22)
        .padding(.bottom, 6)
        .accessibilityElement(children: .combine)
    }
}
