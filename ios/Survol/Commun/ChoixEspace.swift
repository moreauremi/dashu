import SurvolKit
import SwiftUI

extension View {
    /// La pastille de l'espace, en haut à droite, et le menu qui s'en déroule.
    func choixEspace(_ espaces: EspaceActif) -> some View {
        modifier(ChoixEspace(espaces: espaces))
    }
}

private struct ChoixEspace: ViewModifier {
    @Bindable var espaces: EspaceActif
    @State private var gestion = false
    @Environment(\.colorScheme) private var theme

    func body(content: Content) -> some View {
        content
            .toolbar {
                if let choisi = espaces.choisi {
                    ToolbarItem(placement: .topBarTrailing) {
                        Menu { choix } label: {
                            HStack(spacing: 6) {
                                PointEspace(couleur: choisi.color)
                                Text(choisi.name).lineLimit(1)
                                Image(systemName: "chevron.down")
                                    .font(.caption.weight(.semibold))
                                    .accessibilityHidden(true)
                            }
                            .foregroundStyle(Jeton.texte)
                        }
                        // L'ordre du compte, même quand le menu s'ouvre vers le haut.
                        .menuOrder(.fixed)
                        .accessibilityLabel("Espace : \(choisi.name)")
                        .accessibilityHint("Change d’espace")
                    }
                }
            }
            .sheet(isPresented: $gestion) { GestionEspaces(espaces: espaces) }
            .sensoryFeedback(.selection, trigger: espaces.slug)
    }

    @ViewBuilder
    private var choix: some View {
        Picker("Espace", selection: $espaces.slug) {
            ForEach(espaces.ouverts) { espace in
                Label { Text(espace.name) } icon: { Image(uiImage: point(espace.color)) }.tag(espace.slug)
            }
        }
        .pickerStyle(.inline)
        .labelsHidden()
        Divider()
        Button("Gérer les espaces", systemImage: "slider.horizontal.3") { gestion = true }
    }

    /// Un menu du système repeint ses symboles dans sa couleur : une image « originale » garde la nôtre.
    private func point(_ cle: String) -> UIImage {
        var environnement = EnvironmentValues()
        environnement.colorScheme = theme
        let couleur = UIColor(CouleurEspace(cle: cle).resolve(in: environnement))
        return UIImage(systemName: "circle.fill", withConfiguration: UIImage.SymbolConfiguration(scale: .small))!
            .withTintColor(couleur, renderingMode: .alwaysOriginal)
    }
}

/// L'écran Espaces de Plus, ouvert depuis le menu.
private struct GestionEspaces: View {
    let espaces: EspaceActif
    @State private var reglages: ModeleReglages
    @Environment(\.dismiss) private var fermer

    init(espaces: EspaceActif) {
        self.espaces = espaces
        _reglages = State(initialValue: ModeleReglages(session: espaces.session, espaces: espaces))
    }

    var body: some View {
        NavigationStack {
            EcranEspaces(session: espaces.session, espaces: espaces)
                .navigationDestination(for: DestinationReglages.self) { vers in
                    if case .couleur(let slug) = vers { EcranCouleur(slug: slug, espaces: espaces, modele: reglages) }
                }
                .toolbar {
                    ToolbarItem(placement: .topBarTrailing) { Button(role: .close) { fermer() }.tint(Jeton.texte) }
                }
        }
        .overlay(alignment: .bottom) { VueAvis(avis: $reglages.avis) }
    }
}
