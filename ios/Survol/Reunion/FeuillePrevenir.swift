#if DEBUG
import SwiftUI

/// Avant chaque écoute, sans « ne plus afficher ». La case est vide à chaque fois, et rien n'en est gardé.
struct FeuillePrevenir: View {
    let commencer: () -> Void
    @State private var prevenu = false
    @Environment(\.dismiss) private var fermer

    var body: some View {
        NavigationStack {
            List {
                Group {
                    Section {
                        Text("Préviens tout le monde avant d’enregistrer.").font(.title3.bold())
                        VStack(alignment: .leading, spacing: 6) {
                            Text("Dis par exemple :").foregroundStyle(Jeton.texte2)
                            Text("« J’enregistre pour prendre des notes. L’audio sera effacé, je garde le texte. Quelqu’un est contre ? »")
                        }
                        Text("Si une personne refuse, n’enregistre pas. En entreprise, demande d’abord à ton responsable. En cours, demande à l’enseignant.")
                        Text("Enregistrer quelqu’un en cachette peut être un délit.").foregroundStyle(Jeton.texte2)
                    }
                    Section {
                        Toggle("J’ai prévenu tout le monde et personne n’est contre.", isOn: $prevenu)
                    }
                }
                .foregroundStyle(Jeton.texte)
                .listRowBackground(Jeton.carteFeuille)
            }
            .fondDeFeuille()
            .navigationTitle("Prévenir")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Annuler") { fermer() }.tint(Jeton.texte) }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Commencer") {
                        fermer()
                        commencer()
                    }
                    .disabled(!prevenu)
                }
            }
        }
        .presentationDetents([.large])
    }
}
#endif
