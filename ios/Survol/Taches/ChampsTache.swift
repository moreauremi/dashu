import SurvolKit
import SwiftUI

/// Le jour et l'heure d'une tâche. Une heure demande un jour.
struct Echeance: Equatable {
    var jour: Jour?
    var heure: Heure?
}

struct SectionEcheance: View {
    @Binding var echeance: Echeance
    /// Dans une feuille, l'en-tête gris du système (`EnTete`).
    var enFeuille = false

    var body: some View {
        Section {
            JoursProposes(echeance: $echeance)
            Toggle("Jour", isOn: Binding(
                get: { echeance.jour != nil },
                set: { echeance = Echeance(jour: $0 ? Paris.jour(Date()) : nil, heure: nil) }
            ).animation())
            if let jour = echeance.jour {
                ChampJour(titre: "Date", jour: Binding(
                    get: { echeance.jour ?? jour },
                    set: { echeance.jour = $0 }
                ))
                Toggle("Heure", isOn: Binding(
                    get: { echeance.heure != nil },
                    set: { echeance.heure = $0 ? Self.heureProposee : nil }
                ).animation())
                if let heure = echeance.heure {
                    ChampHeure(titre: "À", heure: Binding(
                        get: { echeance.heure ?? heure },
                        set: { echeance.heure = $0 }
                    ))
                }
            }
        } header: {
            if enFeuille { Text("Échéance") } else { EnTete(titre: "Échéance") }
        }
    }

    /// L'heure ronde qui suit maintenant, 22:00 au plus.
    private static var heureProposee: Heure? {
        Heure(heure: min(Horodatage(date: Date()).heure.heure + 1, 22), minute: 0)
    }
}

/// Les jours les plus choisis, en un toucher. L'heure déjà mise reste.
private struct JoursProposes: View {
    @Binding var echeance: Echeance
    @Environment(\.teinte) private var teinte

    var body: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                ForEach(JourPropose.liste(Paris.jour(Date()))) { propose in
                    let choisi = echeance.jour == propose.jour
                    Button(propose.nom) { withAnimation { echeance.jour = propose.jour } }
                        .buttonStyle(.bordered)
                        .buttonBorderShape(.capsule)
                        .tint(choisi ? teinte : Jeton.texte2)
                        .frame(minHeight: 44)
                        .accessibilityAddTraits(choisi ? .isSelected : [])
                }
            }
        }
        .scrollIndicators(.hidden)
        .scrollClipDisabled()
    }
}

/// Les mêmes jours dans un menu, avec « Sans jour » et, s'il est ailleurs, le jour déjà choisi.
struct ChoixDuJour: View {
    @Binding var echeance: Echeance
    let aujourdhui: Jour

    var body: some View {
        let proposes = JourPropose.liste(aujourdhui)
        Picker("Échéance", selection: Binding(
            get: { echeance.jour },
            // L'heure déjà mise reste, sauf sans jour.
            set: { echeance = Echeance(jour: $0, heure: $0 == nil ? nil : echeance.heure) }
        )) {
            ForEach(proposes) { Text($0.nom).tag(Optional($0.jour)) }
            if let jour = echeance.jour, !proposes.contains(where: { $0.jour == jour }) {
                Text(jour.relatif(a: aujourdhui)).tag(Optional(jour))
            }
            Text("Sans jour").tag(Jour?.none)
        }
    }
}

struct JourPropose: Identifiable {
    let nom: String
    let jour: Jour
    var id: Int { jour.numero }

    /// Aujourd'hui, demain, puis le samedi et le lundi qui viennent s'ils sont plus loin.
    static func liste(_ aujourdhui: Jour) -> [JourPropose] {
        let suivants = [6, 1]
            .map { voulu in aujourdhui.ajouter(jours: (voulu - aujourdhui.jourDeSemaine + 7) % 7) }
            .filter { aujourdhui.jours(jusqua: $0) > 1 }
            .sorted()
        return [
            JourPropose(nom: "Aujourd’hui", jour: aujourdhui),
            JourPropose(nom: "Demain", jour: aujourdhui.ajouter(jours: 1)),
        ] + suivants.map { JourPropose(nom: $0.nomDuJour.capitalized, jour: $0) }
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
