// La liste des notes rangée par date de modification, de la plus récente à la plus ancienne.

import Foundation

public enum PeriodeNote: Hashable, Sendable {
    case aujourdhui, hier, septJours, trenteJours
    case mois(annee: Int, mois: Int)

    public init(_ jour: Jour, aujourdhui: Jour) {
        switch jour.jours(jusqua: aujourdhui) {
        // Une horloge en avance : une note de demain est d'aujourd'hui.
        case ...0: self = .aujourdhui
        case 1: self = .hier
        case ...7: self = .septJours
        case ...30: self = .trenteJours
        default: self = .mois(annee: jour.annee, mois: jour.mois)
        }
    }

    public struct Groupe: Identifiable, Sendable {
        public let periode: PeriodeNote
        public var notes: [ResumeNote]
        public var id: PeriodeNote { periode }
    }

    public static func ranger(_ notes: [ResumeNote], aujourdhui: Jour) -> [Groupe] {
        notes.sorted { ($0.updated_at.instant, $0.id) > ($1.updated_at.instant, $1.id) }.reduce(into: []) { groupes, note in
            let periode = PeriodeNote(note.updated_at.jour, aujourdhui: aujourdhui)
            if groupes.last?.periode == periode {
                groupes[groupes.count - 1].notes.append(note)
            } else {
                groupes.append(Groupe(periode: periode, notes: [note]))
            }
        }
    }
}
