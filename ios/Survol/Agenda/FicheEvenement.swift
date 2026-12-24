import SurvolKit
import SwiftUI

/// Un événement en entier. Le tien se modifie ; un cours importé se lit seulement.
struct FicheEvenement: View {
    let modele: ModeleAgenda
    let espaces: EspaceActif
    let evenement: Evenement
    /// Prendre une note sur ce cours ; absent là où l'écran ne sait pas l'ouvrir, et en lecture seule.
    var noter: (() -> Void)?
    let fermer: () -> Void

    @State private var modification = false
    @State private var aSupprimer: Evenement?

    /// L'identifiant d'un événement à toi ; absent pour un agenda importé ou en lecture seule.
    private var modifiable: Int? { espaces.lectureSeule ? nil : evenement.event }

    var body: some View {
        NavigationStack {
            List {
                Group {
                    Section {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(evenement.subject).font(.title2.bold()).foregroundStyle(Jeton.texte)
                            if !evenement.details.isEmpty {
                                Text(evenement.details).foregroundStyle(Jeton.texte2)
                            }
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityAddTraits(.isHeader)
                        Label(evenement.quand, systemImage: "clock")
                        if !evenement.location.isEmpty { Label(evenement.location, systemImage: "mappin") }
                        if let espace = espaces.espace(evenement.space) {
                            Label { Text(espace.name) } icon: { PointEspace(couleur: espace.color) }
                        }
                    } footer: {
                        if evenement.event == nil { Text("Cet événement vient d’un agenda importé : il se modifie là-bas.").foregroundStyle(Jeton.texte2) }
                    }
                    if let noter {
                        Section { Button("Prendre une note", systemImage: "note.text.badge.plus", action: noter) }
                    }
                    if modifiable != nil {
                        Section { Button("Supprimer l’événement", role: .destructive) { aSupprimer = evenement }.foregroundStyle(Jeton.danger) }
                    }
                }
                .listRowBackground(Jeton.carteFeuille)
            }
            .fondDeFeuille()
            .navigationBarTitleDisplayMode(.inline)
            .hautDePage()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(role: .close, action: fermer).tint(Jeton.texte) }
                if modifiable != nil {
                    ToolbarItem(placement: .primaryAction) { Button("Modifier") { modification = true } }
                }
            }
            .navigationDestination(isPresented: $modification) {
                FormulaireEvenement(modele: modele, espaces: espaces, evenement: evenement, termine: fermer)
            }
            .confirmerSuppression($aSupprimer) { evenement in
                if let id = evenement.event { modele.supprimer(id) }
                fermer()
            }
        }
        .presentationDetents([.medium, .large])
    }
}

extension View {
    /// La fiche et le menu de l'appui long demandent la même confirmation.
    func confirmerSuppression(_ choisi: Binding<Evenement?>, faire: @escaping (Evenement) -> Void) -> some View {
        confirmationDialog(
            "Supprimer cet événement ?",
            isPresented: Binding(get: { choisi.wrappedValue != nil }, set: { if !$0 { choisi.wrappedValue = nil } }),
            titleVisibility: .visible,
            presenting: choisi.wrappedValue
        ) { evenement in
            Button("Supprimer", role: .destructive) { faire(evenement) }
            Button("Annuler", role: .cancel) {}
        } message: { evenement in
            Text("« \(evenement.title) » sera supprimé pour de bon.")
        }
    }
}
