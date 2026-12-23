import ActivityKit
import SurvolKit
import SwiftUI
import WidgetKit

/// Le temps restant du Minuteur, sur l'écran verrouillé et dans la Dynamic Island. iOS décompte seul ; à la fin, app fermée,
/// il dit que l'activité est dépassée (`isStale`) : « Terminé ».
struct WidgetSeance: Widget {
    private let adresse = URL(string: "survol-widget://minuteur")

    var body: some WidgetConfiguration {
        ActivityConfiguration(for: SeanceEnDirect.self) { contexte in
            VueSeance(seance: contexte.state, finie: contexte.isStale)
                .padding()
                .widgetURL(adresse)
        } dynamicIsland: { contexte in
            DynamicIsland {
                DynamicIslandExpandedRegion(.bottom) {
                    VueSeance(seance: contexte.state, finie: contexte.isStale)
                }
            } compactLeading: {
                Image(systemName: "timer").accessibilityLabel("Minuteur")
            } compactTrailing: {
                if contexte.isStale {
                    Image(systemName: "checkmark").accessibilityLabel("Terminé")
                } else {
                    // Ce texte prend toute la largeur qu'on lui laisse.
                    Reste(seance: contexte.state).frame(maxWidth: 56)
                }
            } minimal: {
                Image(systemName: contexte.isStale ? "checkmark" : "timer")
                    .accessibilityLabel(contexte.isStale ? "Minuteur terminé" : "Minuteur")
            }
            .widgetURL(adresse)
        }
    }
}

private struct VueSeance: View {
    let seance: SeanceAffichee
    let finie: Bool

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                if !seance.titre.isEmpty {
                    Text(seance.titre).font(.headline).lineLimit(2).privacySensitive()
                }
                Text(finie ? "Terminé" : seance.pause == nil ? "Séance en cours" : "En pause")
                    .font(seance.titre.isEmpty ? .headline : .subheadline)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if !finie {
                Reste(seance: seance).font(.largeTitle).frame(maxWidth: 140)
            }
        }
    }
}

private struct Reste: View {
    let seance: SeanceAffichee

    var body: some View {
        Text(timerInterval: seance.debut...seance.fin, pauseTime: seance.pause, countsDown: true)
            .monospacedDigit()
            .multilineTextAlignment(.trailing)
            .lineLimit(1)
            .minimumScaleFactor(0.6)
    }
}
