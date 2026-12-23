import SurvolKit
import SwiftUI

/// Un cours ou un événement : la couleur de son espace, le titre, l'heure et la salle.
struct CarteCours: View {
    let evenement: Evenement
    let espaces: EspaceActif
    /// « demain », « jeu. 14 janv. » : absent pour aujourd'hui.
    var jour: String?
    /// « encore 35 min »
    var reste: String?
    /// Prendre une note, d'un seul geste ; absent dans la recherche et pour un autre jour.
    var noter: (() -> Void)?
    let ouvrir: () -> Void

    @Environment(\.dynamicTypeSize) private var tailleDuTexte

    var body: some View {
        if let noter {
            // En très grand texte, le mot passe sous le cours au lieu de le serrer.
            let rangee = tailleDuTexte.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(HStackLayout(spacing: 8))
            rangee {
                // Deux boutons dans une ligne : sans style à eux, un toucher ferait les deux.
                carte(chevron: false).buttonStyle(.plain)
                Button(action: noter) {
                    // La forme d'un petit bouton du système, dessinée ici : lui ne se touche que sur sa hauteur, moins de 44 points.
                    Text("Note")
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(.tint)
                        .fixedSize()
                        .padding(.horizontal, 12)
                        .padding(.vertical, 6)
                        .background(.tint.opacity(0.18), in: .capsule)
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(.rect)
                }
                .buttonStyle(.borderless)
                // Dessous, il commence où commence le texte du cours.
                .padding(.leading, tailleDuTexte.isAccessibilitySize ? 16 : 0)
                .accessibilityLabel("Prendre une note sur \(evenement.nomCourt)")
            }
        } else {
            carte(chevron: true)
        }
    }

    private func carte(chevron: Bool) -> some View {
        Button(action: ouvrir) {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 6) {
                    Text(evenement.subject)
                        .font(.headline)
                        .foregroundStyle(Jeton.texte)
                    ALaLigne(espacement: 12) {
                        detail("clock", [jour, evenement.horaire].compactMap(\.self).joined(separator: " · "))
                        if !evenement.location.isEmpty { detail("mappin", evenement.location) }
                        if let reste { detail("hourglass", reste).quiCompte(reste) }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.leading, 16)
                .overlay(alignment: .leading) {
                    Capsule()
                        .fill(CouleurEspace(cle: espaces.espace(evenement.space)?.color ?? ""))
                        .frame(width: 4)
                }
                if chevron {
                    Image(systemName: "chevron.forward")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(Jeton.texte3)
                }
            }
            .padding(.vertical, 6)
            .contentShape(.rect)
        }
        .accessibilityLabel([jour, evenement.lecture(espaces), reste].compactMap(\.self).joined(separator: ", "))
        .accessibilityHint("Ouvre l’événement")
    }

    private func detail(_ symbole: String, _ texte: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 4) {
            Image(systemName: symbole).imageScale(.small)
            Text(texte).monospacedDigit()
        }
        .font(.subheadline)
        .foregroundStyle(Jeton.texte2)
    }
}

enum Delai {
    /// « 19 min », « 2 h », « 2 h 05 »
    static func texte(_ minutes: Int) -> String {
        let (heures, reste) = minutes.quotientAndRemainder(dividingBy: 60)
        if heures == 0 { return "\(reste) min" }
        return reste == 0 ? "\(heures) h" : "\(heures) h \(reste < 10 ? "0" : "")\(reste)"
    }

    /// « dans 19 min » aujourd'hui, « demain » ou « jeu. 14 janv. » sinon.
    static func avant(_ evenement: Evenement, maintenant: Date) -> String {
        let aujourdhui = Paris.jour(maintenant)
        guard evenement.start.jour == aujourdhui else { return evenement.start.jour.relatif(a: aujourdhui) }
        return "dans \(texte(Agenda.minutes(de: maintenant, a: evenement.start)))"
    }
}
