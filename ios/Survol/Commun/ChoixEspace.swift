import SurvolKit
import SwiftUI

extension View {
    /// La pastille de l'espace, en haut à droite, et sa feuille.
    func choixEspace(_ espaces: EspaceActif) -> some View {
        modifier(ChoixEspace(espaces: espaces))
    }
}

private struct ChoixEspace: ViewModifier {
    let espaces: EspaceActif
    @State private var ouverte = false

    func body(content: Content) -> some View {
        content
            .toolbar {
                if let choisi = espaces.choisi {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button { ouverte = true } label: {
                            HStack(spacing: 6) {
                                PointEspace(couleur: choisi.color)
                                Text(choisi.name).lineLimit(1)
                                Image(systemName: "chevron.down")
                                    .font(.caption.weight(.semibold))
                                    .accessibilityHidden(true)
                            }
                            .foregroundStyle(Jeton.texte)
                        }
                        .accessibilityLabel("Espace : \(choisi.name)")
                        .accessibilityHint("Change d’espace")
                    }
                }
            }
            .sheet(isPresented: $ouverte) { FeuilleEspaces(espaces: espaces) }
            .sensoryFeedback(.selection, trigger: espaces.slug)
    }
}

private struct FeuilleEspaces: View {
    let espaces: EspaceActif
    @Environment(\.dismiss) private var fermer

    var body: some View {
        NavigationStack {
            List(espaces.ouverts) { espace in
                Button {
                    espaces.slug = espace.slug
                    fermer()
                } label: {
                    HStack(spacing: 12) {
                        PastilleEspace(espace: espace)
                        VStack(alignment: .leading) {
                            Text(espace.name)
                                .fontWeight(espace.slug == espaces.slug ? .semibold : .regular)
                                .foregroundStyle(Jeton.texte)
                            if espace.slug == EspaceActif.ensemble {
                                Text("Tous tes espaces réunis")
                                    .font(.footnote)
                                    .foregroundStyle(Jeton.texte2)
                            }
                        }
                        Spacer()
                        if espace.slug == espaces.slug {
                            Image(systemName: "checkmark")
                                .fontWeight(.semibold)
                                .foregroundStyle(.tint)
                        }
                    }
                }
                .listRowBackground(Jeton.carteFeuille)
                .accessibilityAddTraits(espace.slug == espaces.slug ? .isSelected : [])
            }
            .fondDeFeuille()
            .navigationTitle("Espaces")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) { Button(role: .close) { fermer() }.tint(Jeton.texte) }
            }
        }
        .presentationDetents([.medium, .large])
    }
}
