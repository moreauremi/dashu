import SurvolKit
import SwiftUI

/// Le jour et l'heure d'une tâche. Une heure demande un jour.
struct Echeance: Equatable {
    var jour: Jour?
    var heure: Heure?
}

struct SectionEcheance: View {
    @Binding var echeance: Echeance

    var body: some View {
        Section("Échéance") {
            Toggle("Jour", isOn: Binding(
                get: { echeance.jour != nil },
                set: { echeance = Echeance(jour: $0 ? Paris.jour(Date()) : nil, heure: nil) }
            ))
            if let jour = echeance.jour {
                ChampJour(titre: "Date", jour: Binding(
                    get: { echeance.jour ?? jour },
                    set: { echeance.jour = $0 }
                ))
                Toggle("Heure", isOn: Binding(
                    get: { echeance.heure != nil },
                    set: { echeance.heure = $0 ? Self.heureProposee : nil }
                ))
                if let heure = echeance.heure {
                    ChampHeure(titre: "À", heure: Binding(
                        get: { echeance.heure ?? heure },
                        set: { echeance.heure = $0 }
                    ))
                }
            }
        }
    }

    /// L'heure ronde qui suit maintenant, 22:00 au plus.
    private static var heureProposee: Heure? {
        Heure(heure: min(Horodatage(date: Date()).heure.heure + 1, 22), minute: 0)
    }
}

struct ChoixPriorite: View {
    @Binding var priorite: PrioriteTache

    var body: some View {
        Picker("Priorité", selection: $priorite) {
            ForEach([PrioriteTache.high, .normal, .low], id: \.self) { Text($0.titre) }
        }
    }
}

/// L'espace où ranger un élément : ceux où l'on peut écrire.
struct ChoixDeLEspace: View {
    let espaces: EspaceActif
    @Binding var slug: String

    var body: some View {
        Picker("Espace", selection: $slug) {
            ForEach(espaces.ouverts) { Text($0.name).tag($0.slug) }
            // Un espace archivé garde ses éléments : on montre le sien, sans le proposer ailleurs.
            if let archive = espaces.espace(slug), archive.archived { Text(archive.name).tag(archive.slug) }
        }
    }
}
