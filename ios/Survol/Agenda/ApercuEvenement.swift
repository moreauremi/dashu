import SurvolKit
import SwiftUI

/// L'aperçu de l'appui long : le cours, son heure, sa salle. Tout est déjà chargé.
struct ApercuEvenement: View {
    let evenement: Evenement
    let espaces: EspaceActif

    var body: some View {
        let espace = espaces.espace(evenement.space)
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(evenement.subject).font(.title3.bold()).foregroundStyle(Jeton.texte)
                if !evenement.details.isEmpty { Text(evenement.details).foregroundStyle(Jeton.texte2) }
            }
            Group {
                Label(evenement.quand, systemImage: "clock").monospacedDigit()
                if !evenement.location.isEmpty { Label(evenement.location, systemImage: "mappin") }
                if let espace { Label { Text(espace.name) } icon: { PointEspace(couleur: espace.color) } }
            }
            .font(.subheadline)
            .foregroundStyle(Jeton.texte)
        }
        .padding(.leading, 16)
        .overlay(alignment: .leading) {
            Capsule().fill(CouleurEspace(cle: espace?.color ?? "")).frame(width: 4)
        }
        .padding()
        .frame(width: 320, alignment: .leading)
        .background(Jeton.carte)
    }
}
