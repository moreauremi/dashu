// Développement et tests seulement : la version livrée n'a ni faux serveur ni coffre en mémoire (ios.yml le contrôle).
#if DEBUG
// Les candidatures du mode `-essai`, avec les règles de src/candidatures/mod.rs que l'écran peut voir : l'organisme
// obligatoire, la date du jour pour une étape avancée, « À relancer » après 10 jours.

import Foundation

extension Etat {
    mutating func repondreCandidatures(_ methode: String, _ id: Int?, _ corps: [String: Any], aujourdhui: Jour) throws -> (Int, Data) {
        guard let id else {
            guard methode == "POST" else { return (200, try JSONEncoder().encode(candidatures)) }
            let vide = Candidature(
                id: (candidatures.map(\.id).max() ?? 0) + 1, organization: "", position: "", link: "", stage: .to_send,
                contact_name: "", contact_email: "", note: "", needs_follow_up: false
            )
            let creee = try Self.modifiee(vide, corps, aujourdhui)
            candidatures.insert(creee, at: 0)
            return (201, try JSONEncoder().encode(creee))
        }
        guard let i = candidatures.firstIndex(where: { $0.id == id }) else {
            throw ErreurEssai(code: 404, message: "candidature introuvable")
        }
        switch methode {
        case "PATCH":
            candidatures[i] = try Self.modifiee(candidatures[i], corps, aujourdhui)
        case "DELETE":
            candidatures.remove(at: i)
            return (204, Data())
        default:
            break
        }
        return (200, try JSONEncoder().encode(candidatures[i]))
    }

    private static func modifiee(_ c: Candidature, _ corps: [String: Any], _ aujourdhui: Jour) throws -> Candidature {
        var champs = try JSONSerialization.jsonObject(with: JSONEncoder().encode(c)) as? [String: Any] ?? [:]
        for (cle, valeur) in corps {
            // Une date ou une heure vide s'efface.
            let efface = (cle.hasSuffix("_on") || cle.hasSuffix("_at")) && (valeur as? String) == ""
            champs[cle] = efface ? nil : valeur
        }
        guard var m = try? JSONDecoder().decode(Candidature.self, from: JSONSerialization.data(withJSONObject: champs)) else {
            throw ErreurEssai(code: 400, message: "candidature invalide")
        }
        guard !m.organization.isEmpty else {
            throw ErreurEssai(code: 400, message: "Donne le nom de l'entreprise ou de l'école.")
        }
        if m.stage != .to_send { m.sent_on = m.sent_on ?? aujourdhui }
        if m.stage == .answered { m.answered_on = m.answered_on ?? aujourdhui }
        let attente = (m.follow_up_on ?? m.sent_on)?.jours(jusqua: aujourdhui) ?? 0
        m.needs_follow_up = m.stage == .sent && attente >= 10
        m.days_without_answer = m.needs_follow_up ? attente : nil
        return m
    }
}
#endif
