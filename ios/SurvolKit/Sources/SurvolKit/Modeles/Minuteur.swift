// Minuteur : `GET /minuteur` et ses actions (src/api/minuteur.rs). Le serveur calcule le reste ; l'app le décompte.

import Foundation

public enum PhaseMinuteur: String, Codable, Sendable {
    case work, paused
    case pause = "break"
}

public struct SeanceMinuteur: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var phase: PhaseMinuteur
    public var task_id: Int?
    /// Le titre de la tâche ; vide pour une séance sans tâche.
    public var title: String
    /// Secondes de la pause qui suit.
    public var break_s: Int
    /// Secondes qu'il reste dans la phase, et durée de la phase.
    public var remaining_s: Int
    public var phase_s: Int
}

public struct EtatMinuteur: Codable, Sendable, Hashable {
    public var session: SeanceMinuteur?
}

/// `POST /minuteur/start`. `space` ne sert que sans tâche.
public struct DepartMinuteur: Encodable, Sendable {
    public var task_id: Int?
    public var space: String?
    public var minutes: Int
    public var break_minutes: Int
    public init(task_id: Int? = nil, space: String? = nil, minutes: Int, break_minutes: Int) {
        self.task_id = task_id
        self.space = space
        self.minutes = minutes
        self.break_minutes = break_minutes
    }
}
