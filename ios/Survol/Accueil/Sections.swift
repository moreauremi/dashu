import SurvolKit
import SwiftUI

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

/// Ce que l'écran dit quand il n'y a rien à montrer : une phrase, sans carte autour.
struct PhraseDuMoment: View {
    let texte: String

    var body: some View {
        Text(texte)
            .font(.title3)
            .foregroundStyle(Jeton.texte)
            // Alignée sur le titre. La section va d'un bord à l'autre : sinon, son coin arrondi rogne la première lettre.
            .scenePadding(.horizontal)
            .listRowBackground(Color.clear)
            .listRowSeparator(.hidden)
            .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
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
            // Sans identité à elles, dans une feuille, la première et la dernière restent en trou à la place des vraies lignes.
            .id("fantome-\(rang)")
        }
    }
}
