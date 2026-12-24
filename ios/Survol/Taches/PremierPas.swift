import SwiftUI

/// Un module qu'on ouvre pour la première fois : une phrase, un exemple à toucher, un bouton. Pas de visite guidée.
struct PremierPas<Exemple: View>: View {
    let phrase: String
    let bouton: String
    let agir: () -> Void
    @ViewBuilder let exemple: Exemple

    var body: some View {
        ScrollView {
            VStack(spacing: 24) {
                Text(phrase)
                    .font(.title3)
                    .foregroundStyle(Jeton.texte)
                    .multilineTextAlignment(.center)
                exemple
                Button(action: agir) {
                    Text(bouton).fontWeight(.semibold).frame(maxWidth: .infinity, minHeight: 32)
                }
                .buttonStyle(.plein)
            }
            .frame(maxWidth: 400)
            .padding(24)
            .frame(maxWidth: .infinity)
        }
        // Au milieu quand tout tient ; en très grand texte, il défile.
        .defaultScrollAnchor(.center, for: .alignment)
        .scrollBounceBehavior(.basedOnSize)
    }
}

/// L'exemple d'un premier pas : le toucher ouvre la vraie feuille, déjà remplie. Rien ne se crée sans « Ajouter ».
struct CarteExemple: View {
    let titre: String
    let detail: String
    let toucher: () -> Void

    var body: some View {
        Button(action: toucher) {
            VStack(alignment: .leading, spacing: 6) {
                Text(titre).font(.headline).foregroundStyle(Jeton.texte)
                Text(detail).font(.subheadline).foregroundStyle(Jeton.texte2)
            }
            .multilineTextAlignment(.leading)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(16)
            .background(Jeton.carte, in: .rect(cornerRadius: 20))
            .contentShape(.rect(cornerRadius: 20))
        }
        .buttonStyle(.plain)
        .accessibilityHint("Exemple")
    }
}
