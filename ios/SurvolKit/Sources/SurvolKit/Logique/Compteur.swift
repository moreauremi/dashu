// Le compteur du minuteur, à toute heure et sans réseau. L'horloge de l'iPhone ne sert qu'à mesurer le temps passé
// depuis la réponse : une horloge fausse ne décale ni l'écran ni la notification.

import Foundation

public struct Compteur: Sendable, Hashable {
    public let seance: SeanceMinuteur
    /// Quand l'app a reçu cette réponse.
    public let recue: Date

    public init(seance: SeanceMinuteur, recue: Date) {
        self.seance = seance
        self.recue = recue
    }

    public struct Vue: Sendable, Hashable {
        public let phase: PhaseMinuteur
        public let reste: Int
        public let total: Int

        /// La part de l'anneau, de 1 à 0. En marche, celle de la seconde qui vient : l'anneau y va d'un mouvement
        /// continu pendant que le chiffre reste.
        public var anneau: Double {
            guard total > 0 else { return 0 }
            return Double(max(0, phase == .paused ? reste : reste - 1)) / Double(total)
        }
        /// « 24:59 », et « 120:00 » au-delà de 99 minutes, comme le site.
        public var texte: String {
            let (m, s) = reste.quotientAndRemainder(dividingBy: 60)
            return "\(m < 10 ? "0" : "")\(m):\(s < 10 ? "0" : "")\(s)"
        }
    }

    /// Le travail fini passe en pause, la pause finie ferme la séance (`nil`) : comme `minuteur::avancer` du serveur.
    public func vue(a date: Date) -> Vue? {
        guard seance.phase != .paused else {
            return Vue(phase: .paused, reste: seance.remaining_s, total: seance.phase_s)
        }
        let passees = max(0, Int(date.timeIntervalSince(recue).rounded(.down)))
        let reste = seance.remaining_s - passees
        if reste > 0 { return Vue(phase: seance.phase, reste: reste, total: seance.phase_s) }
        guard seance.phase == .work, seance.break_s + reste > 0 else { return nil }
        return Vue(phase: .pause, reste: seance.break_s + reste, total: seance.break_s)
    }

    /// Quand la phase en cours s'achève ; `nil` si la séance est suspendue.
    public var finDePhase: Date? {
        seance.phase == .paused ? nil : recue.addingTimeInterval(TimeInterval(seance.remaining_s))
    }
}

public enum GesteMinuteur: String, Sendable { case pause, resume, stop, extend, done }

extension Compteur {
    /// Une séance qui commence, montrée avant la réponse du serveur.
    public static func depart(id: Int = 0, tache: Int?, titre: String, minutes: Int, pause: Int, a date: Date) -> Compteur {
        Compteur(seance: SeanceMinuteur(id: id, phase: .work, task_id: tache, title: titre, break_s: pause * 60,
                                        remaining_s: minutes * 60, phase_s: minutes * 60), recue: date)
    }

    /// Ce que ce geste donnera (mêmes règles que `src/minuteur`), sans attendre le serveur. `nil` : plus de séance.
    public func apres(_ geste: GesteMinuteur, a date: Date) -> Compteur? {
        guard geste != .stop, let vue = vue(a: date) else { return nil }
        var s = seance
        (s.phase, s.remaining_s, s.phase_s) = (vue.phase, vue.reste, vue.total)
        switch geste {
        case .pause: if s.phase == .work { s.phase = .paused }
        case .resume: if s.phase == .paused { s.phase = .work }
        case .extend:
            // Pendant la pause, le travail reprend.
            if s.phase == .pause { (s.phase, s.remaining_s, s.phase_s) = (.work, 0, 0) }
            s.remaining_s += 300
            s.phase_s += 300
        case .stop, .done: break
        }
        return Compteur(seance: s, recue: date)
    }
}

/// Ce que montre l'écran verrouillé pendant le travail (activité en direct) : iOS décompte seul jusqu'à `fin`.
public struct SeanceAffichee: Codable, Sendable, Hashable {
    /// Vide : une séance sans tâche, ou « Masquer le contenu ».
    public let titre: String
    public let debut: Date
    public let fin: Date
    /// L'instant où le compteur s'arrête, si la séance est suspendue.
    public let pause: Date?
}

extension Compteur {
    /// Rien pendant la pause qui suit, ni après : comme la notification de fin.
    public func affichee(a date: Date, discret: Bool) -> SeanceAffichee? {
        guard let vue = vue(a: date), vue.phase != .pause else { return nil }
        let fin = finDePhase ?? date.addingTimeInterval(TimeInterval(vue.reste))
        // Jamais après la fin, même si le serveur donnait une durée plus courte que le reste.
        return SeanceAffichee(titre: discret ? "" : seance.title,
                              debut: fin.addingTimeInterval(-TimeInterval(max(vue.total, vue.reste))), fin: fin,
                              pause: vue.phase == .paused ? date : nil)
    }
}

extension Rappels {
    public static let idMinuteur = "minuteur"

    /// La notification de fin de séance ; rien pour une séance suspendue, déjà en pause ou finie.
    public static func finDeSeance(_ compteur: Compteur?, discret: Bool, maintenant: Date) -> Rappel? {
        guard let compteur, compteur.seance.phase == .work, let fin = compteur.finDePhase, fin > maintenant else { return nil }
        return Rappel(id: idMinuteur, sorte: .minuteur, jour: Paris.jour(fin), date: fin, titre: "Séance terminée",
                      texte: discret ? "" : compteur.seance.title)
    }
}
