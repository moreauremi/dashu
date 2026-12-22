import SurvolKit
import SwiftUI

/// Une note dans l'Accueil ou la recherche. « Écrit en ce moment » n'y est pas : le serveur ne le dit pas
/// dans la liste des notes, et on ne le devine pas.
struct LigneNoteRecente: View {
    let note: ResumeNote
    /// Dans la vue d'ensemble seulement.
    let espace: Espace?
    let aujourdhui: Jour
    /// Le passage trouvé par la recherche.
    var extrait: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(note.title.isEmpty ? "Sans titre" : note.title)
                .font(.headline)
                .foregroundStyle(note.title.isEmpty ? Jeton.texte2 : Jeton.texte)
                .lineLimit(2)
            if let extrait, !extrait.isEmpty {
                Text(extrait).font(.subheadline).foregroundStyle(Jeton.texte2).lineLimit(2)
            }
            HStack(spacing: 6) {
                if let espace {
                    PointEspace(couleur: espace.color)
                    Text(espace.name)
                    Text("·").accessibilityHidden(true)
                }
                Text(quand).monospacedDigit()
            }
            .font(.footnote)
            .foregroundStyle(Jeton.texte2)
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }

    private var quand: String { "\(note.updated_at.jour.relatif(a: aujourdhui)) · \(note.updated_at.heure)" }
}
