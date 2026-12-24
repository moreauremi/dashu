// Candidatures : l'ordre de chaque étape et « À relancer », avec les règles de `trier` (src/candidatures/mod.rs).

import Foundation

extension Array where Element == Candidature {
    /// Les envois du plus ancien, les entretiens par date, les réponses de la plus récente ; sans date, après.
    /// « À envoyer » garde l'ordre de l'API.
    public func etape(_ etape: EtapeCandidature) -> [Candidature] {
        let siennes = filter { $0.stage == etape }
        switch etape {
        case .to_send:
            return siennes
        case .sent:
            return siennes.sorted { ($0.sent_on?.numero ?? .max, $0.id) < ($1.sent_on?.numero ?? .max, $1.id) }
        case .interview:
            func rang(_ c: Candidature) -> (Int, Int, Int) {
                (c.interview_on?.numero ?? .max, c.interview_at?.minutes ?? -1, c.id)
            }
            return siennes.sorted { rang($0) < rang($1) }
        case .answered:
            return siennes.sorted { ($0.answered_on?.numero ?? .min, $0.id) > ($1.answered_on?.numero ?? .min, $1.id) }
        }
    }

    /// Celle qui attend depuis le plus longtemps d'abord.
    public var aRelancer: [Candidature] {
        filter(\.needs_follow_up).sorted { ($0.days_without_answer ?? 0, $1.id) > ($1.days_without_answer ?? 0, $0.id) }
    }
}
