// Tâches : les sections de l'app. Plus fines que celles du site (`section_of`, src/tasks/mod.rs) : aujourd'hui et demain à part.

import Foundation

public enum SectionTaches: Int, CaseIterable, Sendable {
    case enRetard, aujourdhui, demain, plusTard

    public var titre: String {
        switch self {
        case .enRetard: return "En retard"
        case .aujourdhui: return "Aujourd’hui"
        case .demain: return "Demain"
        case .plusTard: return "Plus tard"
        }
    }
}

public struct GroupeTaches: Sendable, Equatable {
    public let section: SectionTaches
    public let taches: [Tache]
}

/// Après demain, et sans échéance : plus tard.
public func section(echeance: Jour?, aujourdhui: Jour) -> SectionTaches {
    guard let jour = echeance else { return .plusTard }
    let ecart = aujourdhui.jours(jusqua: jour)
    if ecart < 0 { return .enRetard }
    return ecart == 0 ? .aujourdhui : ecart == 1 ? .demain : .plusTard
}

/// Les tâches À faire et En cours rangées par section, dans l'ordre de l'API, sans les sections vides.
/// Une tâche faite n'a pas de section (comme sur le site).
public func sections(_ taches: [Tache], aujourdhui: Jour) -> [GroupeTaches] {
    let ouvertes = taches.filter { $0.status != .done }
    return SectionTaches.allCases.compactMap { s in
        let groupe = ouvertes.filter { section(echeance: $0.due_date, aujourdhui: aujourdhui) == s }
        return groupe.isEmpty ? nil : GroupeTaches(section: s, taches: groupe)
    }
}

/// Le prochain jour où quelque chose est à rendre, dans la semaine, et ses tâches ; rien si elle est vide.
public func prochaineEcheance(_ taches: [Tache], apres aujourdhui: Jour) -> (jour: Jour, taches: [Tache])? {
    let ouvertes = taches.filter { $0.status != .done }
    let jours = ouvertes.compactMap(\.due_date).filter { (1...7).contains(aujourdhui.jours(jusqua: $0)) }
    guard let jour = jours.min() else { return nil }
    return (jour, ouvertes.filter { $0.due_date == jour }.sorted { ($0.due_time?.minutes ?? .max, $0.id) < ($1.due_time?.minutes ?? .max, $1.id) })
}
