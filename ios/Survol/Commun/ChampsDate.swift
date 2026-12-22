import SurvolKit
import SwiftUI

/// Le sélecteur de date du système, sur un `Jour`.
struct ChampJour: View {
    let titre: String
    @Binding var jour: Jour

    var body: some View {
        DatePicker(
            titre,
            selection: Binding(
                get: { Paris.debut(jour, heure: Self.midi) },
                set: { jour = Paris.jour($0) }
            ),
            displayedComponents: .date
        )
        .aParis()
    }

    /// Midi existe tous les jours, même aux changements d'heure.
    private static let midi = Heure(heure: 12, minute: 0)!
}

/// Le sélecteur d'heure du système, sur une `Heure`.
struct ChampHeure: View {
    let titre: String
    @Binding var heure: Heure

    var body: some View {
        DatePicker(
            titre,
            selection: Binding(
                get: { Paris.debut(Self.repere, heure: heure) },
                set: { heure = Horodatage(date: $0).heure }
            ),
            displayedComponents: .hourAndMinute
        )
        .aParis()
    }

    /// Un jour sans changement d'heure : seule l'heure compte.
    private static let repere = Jour(annee: 2027, mois: 1, jour: 11)!
}

private extension View {
    /// Survol est à l'heure de Paris, où que soit l'iPhone.
    func aParis() -> some View {
        let fuseau = TimeZone(identifier: "Europe/Paris") ?? .current
        let langue = Locale(identifier: "fr_FR")
        var calendrier = Calendar(identifier: .gregorian)
        calendrier.timeZone = fuseau
        calendrier.locale = langue
        return environment(\.calendar, calendrier)
            .environment(\.timeZone, fuseau)
            .environment(\.locale, langue)
    }
}
