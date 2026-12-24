// Les rappels locaux : quoi, quand, avec quels mots. Tout le programme se recalcule à chaque changement et remplace le
// précédent : un cours déplacé change d'heure, un cours annulé (absent du flux) n'a plus de rappel.

import Foundation

public struct ReglagesRappels: Sendable, Hashable {
    /// Minutes avant un cours ou un événement ; 0 : pas de rappel.
    public var cours: Int
    public var taches: Bool
    /// L'écran verrouillé dit qu'il y a quelque chose, pas quoi (exigence 25).
    public var discret: Bool

    public init(cours: Int = 0, taches: Bool = false, discret: Bool = true) {
        self.cours = cours
        self.taches = taches
        self.discret = discret
    }

    public var actif: Bool { cours > 0 || taches }
}

public struct Rappel: Sendable, Hashable, Identifiable {
    public enum Sorte: String, Sendable { case cours, tache, minuteur }

    public let id: String
    public let sorte: Sorte
    /// Le jour de l'événement ou de l'échéance : là où mène le rappel touché.
    public let jour: Jour
    public let date: Date
    public let titre: String
    public let texte: String
}

public enum Rappels {
    /// iOS ne garde que les 64 prochaines notifications locales d'une app.
    public static let maximum = 64
    /// L'heure du rappel des tâches qui n'en ont pas.
    public static let heureParDefaut = Heure(heure: 9, minute: 0)!

    /// Les rappels à venir, du plus proche au plus lointain. Les événements et les tâches des espaces archivés sont déjà ôtés.
    public static func programme(evenements: [Evenement], taches: [Tache], reglages: ReglagesRappels,
                                 maintenant: Date) -> [Rappel] {
        var rappels: [Rappel] = []
        if reglages.cours > 0 {
            rappels += evenements.filter { !$0.occupeLaJournee }.map { cours($0, avant: reglages.cours, discret: reglages.discret) }
        }
        if reglages.taches { rappels += echeances(taches, discret: reglages.discret) }
        return Array(
            rappels
                .filter { $0.date > maintenant }
                .sorted { ($0.date, $0.id) < ($1.date, $1.id) }
                .prefix(maximum)
        )
    }

    private static func cours(_ e: Evenement, avant minutes: Int, discret: Bool) -> Rappel {
        let delai = minutes == 60 ? "1 h" : "\(minutes) min"
        return Rappel(
            id: "cours|\(e.id)",
            sorte: .cours,
            jour: e.start.jour,
            date: e.start.date.addingTimeInterval(TimeInterval(-60 * minutes)),
            titre: discret ? "Ça commence dans \(delai)" : e.nomCourt,
            texte: discret ? "" : "Dans \(delai)" + (e.location.isEmpty ? "" : " · \(e.location)")
        )
    }

    /// Une tâche avec une heure : un rappel à cette heure. Celles d'un même jour sans heure : un seul rappel pour toutes.
    private static func echeances(_ taches: [Tache], discret: Bool) -> [Rappel] {
        var rappels: [Rappel] = []
        var sansHeure: [Jour: [Tache]] = [:]
        for tache in taches where tache.status != .done {
            guard let jour = tache.due_date else { continue }
            guard let heure = tache.due_time else {
                sansHeure[jour, default: []].append(tache)
                continue
            }
            rappels.append(Rappel(
                id: "tache|\(tache.id)",
                sorte: .tache,
                jour: jour,
                date: Paris.debut(jour, heure: heure),
                titre: discret ? "Une tâche arrive à échéance" : tache.title,
                texte: discret ? "" : "À faire à \(heure)"
            ))
        }
        for (jour, liste) in sansHeure {
            let nombre = liste.count == 1 ? "1 tâche à faire aujourd’hui" : "\(liste.count) tâches à faire aujourd’hui"
            rappels.append(Rappel(
                id: "taches|\(jour)",
                sorte: .tache,
                jour: jour,
                date: Paris.debut(jour, heure: heureParDefaut),
                titre: nombre,
                texte: discret ? "" : liste.sorted { $0.id < $1.id }.map(\.title).joined(separator: ", ")
            ))
        }
        return rappels
    }
}
