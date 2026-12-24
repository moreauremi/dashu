// Agenda : `GET /calendar` (EventOut de src/api/mod.rs) et `/events` (src/api/agenda.rs).

import Foundation

/// Une ligne de `GET /calendar` : un cours d'un flux iCal ou un événement créé dans Survol.
public struct Evenement: Codable, Sendable, Hashable {
    /// Titre complet, tel que dans le flux iCal.
    public var title: String
    /// Matière (début du titre Pronote).
    public var subject: String
    /// Professeur, groupe…
    public var details: String
    public var location: String
    public var start: Horodatage
    /// Fin exclusive : un événement « journée entière » finit à minuit du lendemain.
    public var end: Horodatage
    public var all_day: Bool
    public var space: String
    /// Identifiant d'un événement créé dans Survol (modifiable par `/events/{id}`) ; absent pour un cours d'un flux.
    public var event: Int?
}

extension Evenement: Identifiable {
    /// Un événement de Survol garde le sien quand il change d'heure : il se déplace à l'écran, il n'est pas remplacé.
    /// Le serveur n'en donne pas aux cours des flux. L'espace et la salle comptent aussi : deux groupes ont le même cours à la
    /// même heure.
    public var id: String { event.map { "evenement-\($0)" } ?? "\(start)|\(end)|\(title)|\(space)|\(location)" }
}

extension Evenement {
    /// Ce que `GET /calendar` rendra pour cet événement.
    public init(_ perso: EvenementPerso) {
        self.init(title: perso.title, subject: perso.title, details: "", location: perso.location, start: perso.start, end: perso.end,
                  all_day: perso.all_day, space: perso.space, event: perso.id)
    }
}

/// Un événement créé dans Survol : `GET`, `POST`, `PATCH /events/{id}`.
public struct EvenementPerso: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var title: String
    public var location: String
    public var start: Horodatage
    public var end: Horodatage
    public var all_day: Bool
    public var space: String
}

/// `POST /events` et `PATCH /events/{id}` : le jour, puis `HH:MM` à l'heure de Paris (sauf `all_day`).
public struct CorpsEvenement: Encodable, Sendable {
    public var title: String?
    public var date: Jour?
    public var start: Heure?
    public var end: Heure?
    public var all_day: Bool?
    public var location: String?
    public var space: String?

    public init(title: String? = nil, date: Jour? = nil, start: Heure? = nil, end: Heure? = nil,
                all_day: Bool? = nil, location: String? = nil, space: String? = nil) {
        self.title = title
        self.date = date
        self.start = start
        self.end = end
        self.all_day = all_day
        self.location = location
        self.space = space
    }
}

/// `POST /calendar/refresh`.
public struct Actualisation: Codable, Sendable, Hashable {
    public let sources: Int
    public let failures: Int
}
