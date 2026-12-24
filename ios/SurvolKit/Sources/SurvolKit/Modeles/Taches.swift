// Tâches : `GET /tasks`, `POST /tasks`, `PATCH /tasks/{id}` (src/api/mod.rs, TaskOut).
// Les noms de champs sont ceux de l'API, tels quels (aucune conversion de clés).

import Foundation

/// Colonne du Kanban. Une valeur inconnue devient `todo` : une nouvelle colonne ne casse pas l'écran.
public enum StatutTache: String, Codable, Sendable, CaseIterable {
    case todo, doing, done

    public init(from decodeur: any Decoder) throws {
        self = StatutTache(rawValue: try decodeur.singleValueContainer().decode(String.self)) ?? .todo
    }
}

/// Une valeur inconnue devient `normal`.
public enum PrioriteTache: String, Codable, Sendable, CaseIterable {
    case low, normal, high

    public init(from decodeur: any Decoder) throws {
        self = PrioriteTache(rawValue: try decodeur.singleValueContainer().decode(String.self)) ?? .normal
    }
}

public struct SousTache: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var title: String
    public var done: Bool

    /// Montrée avant la réponse du serveur (numéro négatif).
    public init(id: Int, title: String, done: Bool = false) {
        self.id = id
        self.title = title
        self.done = done
    }
}

public struct Tache: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var title: String
    public var done: Bool
    public var status: StatutTache
    public var due_date: Jour?
    public var due_time: Heure?
    public var priority: PrioriteTache
    public var note: String
    public var items: [SousTache]
    /// `daily`, `weekdays`, `weekly:1,3,5`, `monthly:31`, ou absent.
    public var `repeat`: String?
    /// Slug de l'espace.
    public var space: String
    // Lot S2 : absent tant que le serveur ne le rend pas.
    public var done_at: Horodatage?
}

/// `POST /tasks`. Sans `due_date`, le serveur met aujourd'hui.
public struct NouvelleTache: Encodable, Sendable {
    public var title: String
    public var space: String
    public var due_date: Jour?
    public var due_time: Heure?
    public var priority: PrioriteTache?
    public var note: String?
    public var `repeat`: String?
    /// Clé d'envoi (§ 6.1) : un serveur plus ancien l'ignore.
    var key: String?

    public init(title: String, space: String, due_date: Jour? = nil, due_time: Heure? = nil,
                priority: PrioriteTache? = nil, note: String? = nil, `repeat`: String? = nil) {
        self.title = title
        self.space = space
        self.due_date = due_date
        self.due_time = due_time
        self.priority = priority
        self.note = note
        self.repeat = `repeat`
    }
}

extension NouvelleTache {
    /// Ce qu'un `POST` sait dire d'une tâche ; le reste (`status`, sans échéance) suit par `ModifTache(complete:)`.
    init(_ t: Tache, cle: String) {
        self.init(title: t.title, space: t.space, due_date: t.due_date, due_time: t.due_time, priority: t.priority, note: t.note, repeat: t.repeat)
        key = cle
    }
}

extension ModifTache {
    /// Tous les champs : le refaire donne le même résultat.
    init(complete t: Tache) {
        self.init(title: t.title, status: t.status, due_date: t.due_date.map { .valeur($0) } ?? .nul,
                  due_time: t.due_date == nil ? nil : t.due_time?.description ?? "", priority: t.priority, note: t.note,
                  repeat: t.repeat ?? "", space: t.space)
    }
}

extension Tache {
    /// La tâche telle qu'elle se montre avant la réponse du serveur : un numéro négatif, jamais envoyé.
    public init(locale id: Int, _ nouvelle: NouvelleTache) {
        self.init(id: id, title: nouvelle.title, done: false, status: .todo, due_date: nouvelle.due_date, due_time: nouvelle.due_time,
                  priority: nouvelle.priority ?? .normal, note: nouvelle.note ?? "", items: [], repeat: nouvelle.repeat,
                  space: nouvelle.space, done_at: nil)
    }
}

/// Un champ d'un `PATCH` : absent (inchangé), une valeur, ou `null` explicite (lot S2 : `due_date: null`).
public enum Champ<T: Sendable>: Sendable {
    case inchange
    case valeur(T)
    case nul
}

/// `PATCH /tasks/{id}` : seuls les champs donnés sont envoyés. `done` ou `status`, pas les deux.
public struct ModifTache: Encodable, Sendable {
    public var title: String?
    public var done: Bool?
    public var status: StatutTache?
    public var due_date: Champ<Jour> = .inchange
    /// Chaîne vide : plus d'heure (règle du serveur).
    public var due_time: String?
    public var priority: PrioriteTache?
    public var note: String?
    /// Chaîne vide : ne plus répéter.
    public var `repeat`: String?
    /// Déplace la tâche vers cet espace.
    public var space: String?

    public init(title: String? = nil, done: Bool? = nil, status: StatutTache? = nil, due_date: Champ<Jour> = .inchange,
                due_time: String? = nil, priority: PrioriteTache? = nil, note: String? = nil,
                `repeat`: String? = nil, space: String? = nil) {
        self.title = title
        self.done = done
        self.status = status
        self.due_date = due_date
        self.due_time = due_time
        self.priority = priority
        self.note = note
        self.repeat = `repeat`
        self.space = space
    }

    private enum CodingKeys: String, CodingKey {
        case title, done, status, due_date, due_time, priority, note, `repeat`, space
    }

    public func encode(to encodeur: any Encoder) throws {
        var c = encodeur.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(title, forKey: .title)
        try c.encodeIfPresent(done, forKey: .done)
        try c.encodeIfPresent(status, forKey: .status)
        switch due_date {
        case .inchange: break
        case .valeur(let j): try c.encode(j, forKey: .due_date)
        case .nul: try c.encodeNil(forKey: .due_date)
        }
        try c.encodeIfPresent(due_time, forKey: .due_time)
        try c.encodeIfPresent(priority, forKey: .priority)
        try c.encodeIfPresent(note, forKey: .note)
        try c.encodeIfPresent(`repeat`, forKey: .repeat)
        try c.encodeIfPresent(space, forKey: .space)
    }
}
