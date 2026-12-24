import SwiftUI

/// Modules : ce que chaque compte allume pour lui. Éteindre cache l'écran et garde les données.
struct EcranModules: View {
    let espaces: EspaceActif
    @Bindable var modele: ModeleReglages

    struct Module: Identifiable, Sendable {
        let cle: String
        let nom: String
        let detail: String
        let symbole: String
        var id: String { cle }
    }

    /// Éteints tant que le compte ne les allume pas (`actif_par_defaut: false`, `src/registry.rs`).
    nonisolated static let facultatifs = [
        Module(cle: "revisions", nom: "Révisions", detail: "Des fiches à retourner, revues au bon moment.", symbole: "graduationcap"),
        Module(cle: "minuteur", nom: "Minuteur", detail: "Une séance de travail, puis une pause.", symbole: "timer"),
        Module(cle: "candidatures", nom: "Candidatures", detail: "Tes stages et alternances.", symbole: "briefcase"),
        Module(cle: "tableaux", nom: "Tableaux", detail: "Un tableau blanc à plusieurs : dessins, schémas, post-it.", symbole: "pencil.and.scribble"),
    ]

    var body: some View {
        List {
            Section {
                ForEach(Self.facultatifs) { module in
                    Toggle(isOn: Binding(
                        get: { !espaces.coupes.contains(module.cle) },
                        set: { modele.allumer(module.cle, $0) }
                    )) {
                        Label {
                            VStack(alignment: .leading) {
                                Text(module.nom).foregroundStyle(Jeton.texte)
                                Text(module.detail).font(.subheadline).foregroundStyle(Jeton.texte2)
                            }
                        } icon: {
                            Image(systemName: module.symbole).foregroundStyle(Jeton.texte)
                        }
                    }
                    .disabled(!modele.peutEcrire || espaces.moi == nil)
                }
            } footer: {
                Text("Un module allumé apparaît dans Plus, et peut entrer dans la barre du bas. L’éteindre garde tes données.").foregroundStyle(Jeton.texte2)
            }
        }
        .accessibilityIdentifier("ecran-modules")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .navigationTitle("Modules")
        .navigationBarTitleDisplayMode(.inline)
        .hautDePage()
    }
}
