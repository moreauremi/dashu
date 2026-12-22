import SurvolKit
import SwiftUI

/// Un événement en entier. Le tien se modifie ; un cours importé se lit seulement.
struct FicheEvenement: View {
    let modele: ModeleAgenda
    let espaces: EspaceActif
    let evenement: Evenement
    let fermer: () -> Void

    @State private var modification = false
    @State private var suppression = false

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
                    }
                    Section {
                        Label(quand, systemImage: "clock")
                        if !evenement.location.isEmpty { Label(evenement.location, systemImage: "mappin") }
                        if let espace = espaces.espace(evenement.space) {
                            Label { Text(espace.name) } icon: { PointEspace(couleur: espace.color) }
                        }
                    } footer: {
                        if evenement.event == nil { Text("Cet événement vient d’un agenda importé : il se modifie là-bas.") }
                    }
                    if modifiable != nil {
                        Section { Button("Supprimer l’événement", role: .destructive) { suppression = true } }
                    }
                }
                .listRowBackground(Jeton.carteFeuille)
            }
            .fondDeFeuille()
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(role: .close, action: fermer).tint(Jeton.texte) }
                if modifiable != nil {
                    ToolbarItem(placement: .primaryAction) { Button("Modifier") { modification = true } }
                }
            }
            .navigationDestination(isPresented: $modification) {
                FormulaireEvenement(modele: modele, espaces: espaces, evenement: evenement, termine: fermer)
            }
            .confirmationDialog("Supprimer cet événement ?", isPresented: $suppression, titleVisibility: .visible) {
                Button("Supprimer", role: .destructive) {
                    if let modifiable { withAnimation { modele.supprimer(modifiable) } }
                    fermer()
                }
                Button("Annuler", role: .cancel) {}
            } message: {
                Text("« \(evenement.title) » sera supprimé pour de bon.")
            }
        }
        .presentationDetents([.medium, .large])
    }

    private var quand: String {
        let debut = evenement.start.jour
        // La fin est exclusive : le dernier jour couvert, pas le lendemain.
        let fin = evenement.jours().last ?? debut
        let jours = debut == fin ? debut.complet : "du \(debut.complet) au \(fin.complet)"
        return "\(jours)\n\(evenement.horaire)"
    }
}
