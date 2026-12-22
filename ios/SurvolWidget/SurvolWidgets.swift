import SurvolKit
import SwiftUI
import WidgetKit

@main
struct SurvolWidgets: WidgetBundle {
    var body: some Widget {
        WidgetProchainCours()
        WidgetAujourdhui()
    }
}

struct WidgetProchainCours: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "ProchainCours", provider: Fournisseur()) { moment in
            VueProchainCours(moment: moment)
                .containerBackground(.background, for: .widget)
                .widgetURL(URL(string: "survol-widget://agenda"))
        }
        .configurationDisplayName("Prochain cours")
        .description("La matière, l’heure et la salle.")
        .supportedFamilies([.systemSmall, .systemMedium, .accessoryRectangular, .accessoryInline])
    }
}

struct WidgetAujourdhui: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "Aujourdhui", provider: Fournisseur()) { moment in
            VueAujourdhui(moment: moment)
                .containerBackground(.background, for: .widget)
                .widgetURL(URL(string: "survol-widget://agenda"))
        }
        .configurationDisplayName("Aujourd’hui")
        .description("Le reste de ta journée et tes tâches.")
        .supportedFamilies([.systemSmall, .systemMedium, .accessoryRectangular])
    }
}

/// L'extrait, vu à un instant.
struct Moment: TimelineEntry {
    let date: Date
    /// `nil` : déconnecté, jamais ouvert, iPhone verrouillé, ou extrait trop vieux.
    let extrait: ExtraitWidget?

    init(date: Date, extrait: ExtraitWidget?) {
        self.date = date
        self.extrait = extrait.flatMap { $0.perime(a: date) ? nil : $0 }
    }
}

/// Lit l'extrait laissé par l'app. Ni réseau, ni trousseau.
struct Fournisseur: TimelineProvider {
    func placeholder(in context: Context) -> Moment { exemple }

    func getSnapshot(in context: Context, completion: @escaping (Moment) -> Void) {
        completion(context.isPreview ? exemple : Moment(date: Date(), extrait: lire()))
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<Moment>) -> Void) {
        let maintenant = Date()
        guard let extrait = lire() else {
            // Verrouillé, peut-être : on réessaie. L'app, elle, redemande le dessin dès qu'elle écrit.
            let vide = Moment(date: maintenant, extrait: nil)
            completion(Timeline(entries: [vide], policy: .after(maintenant.addingTimeInterval(1800))))
            return
        }
        completion(Timeline(
            entries: extrait.instants(depuis: maintenant).map { Moment(date: $0, extrait: extrait) },
            policy: .atEnd
        ))
    }

    private func lire() -> ExtraitWidget? { GroupeApps.dossier.flatMap { ExtraitWidget.lire(dossier: $0) } }

    private var exemple: Moment {
        let maintenant = Date()
        return Moment(date: maintenant, extrait: .exemple(a: maintenant))
    }
}
