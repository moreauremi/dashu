// Candidatures : `GET`, `POST /candidatures`, `PATCH`, `DELETE /candidatures/{id}` (src/api/candidatures.rs).
// Personnelles : au compte, sans espace.

import Foundation

/// Une valeur inconnue devient `to_send` : une nouvelle étape ne casse pas l'écran.
public enum EtapeCandidature: String, Codable, Sendable, CaseIterable {
    case to_send, sent, interview, answered

    public init(from decodeur: any Decoder) throws {
        self = EtapeCandidature(rawValue: try decodeur.singleValueContainer().decode(String.self)) ?? .to_send
    }
}

public struct Candidature: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var organization: String
    public var position: String
    public var link: String
    public var stage: EtapeCandidature
    public var sent_on: Jour?
    public var interview_on: Jour?
    public var interview_at: Heure?
    public var answered_on: Jour?
    public var follow_up_on: Jour?
    public var contact_name: String
    public var contact_email: String
    public var note: String
    /// Envoyée sans réponse depuis 10 jours ou plus : le serveur compte.
    public var needs_follow_up: Bool
    public var days_without_answer: Int?
}

extension Candidature {
    /// Ce que rendra le serveur après ce changement d'étape (`candidatures::completer`) : une étape avancée a sa date.
    public func deplacee(vers etape: EtapeCandidature, le jour: Jour) -> Candidature {
        var c = self
        c.stage = etape
        if etape != .to_send, c.sent_on == nil { c.sent_on = jour }
        if etape == .answered, c.answered_on == nil { c.answered_on = jour }
        if etape != .sent {
            c.needs_follow_up = false
            c.days_without_answer = nil
        }
        return c
    }

    /// L'offre, si c'est bien une page web.
    public var offre: URL? {
        guard let url = URL(string: link), ["http", "https"].contains(url.scheme?.lowercased()) else { return nil }
        return url
    }

    /// L'adresse du contact, sans rien qui puisse ajouter un champ au message (`?bcc=…`).
    public var courrier: URL? {
        let permis = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "@.-_+"))
        guard !contact_email.isEmpty, let adresse = contact_email.addingPercentEncoding(withAllowedCharacters: permis) else { return nil }
        return URL(string: "mailto:\(adresse)")
    }
}

/// Le corps d'un `POST` ou d'un `PATCH` : un champ absent ne change pas, une chaîne vide efface.
public struct CorpsCandidature: Encodable, Sendable, Equatable {
    public var organization: String?
    public var position: String?
    public var link: String?
    public var stage: EtapeCandidature?
    public var sent_on: String?
    public var interview_on: String?
    public var interview_at: String?
    public var answered_on: String?
    public var contact_name: String?
    public var contact_email: String?
    public var note: String?

    public init(stage: EtapeCandidature? = nil, sent_on: String? = nil, answered_on: String? = nil) {
        self.stage = stage
        self.sent_on = sent_on
        self.answered_on = answered_on
    }
}

/// Ce que le formulaire tient.
public struct SaisieCandidature: Sendable, Equatable {
    public var organization = ""
    public var position = ""
    public var link = ""
    public var stage = EtapeCandidature.to_send
    public var sent_on: Jour?
    /// Une heure d'entretien demande un jour.
    public var interview_on: Jour? {
        didSet { if interview_on == nil { interview_at = nil } }
    }
    public var interview_at: Heure?
    public var answered_on: Jour?
    public var contact_name = ""
    public var contact_email = ""
    public var note = ""

    public init(_ c: Candidature? = nil) {
        guard let c else { return }
        organization = c.organization
        position = c.position
        link = c.link
        stage = c.stage
        sent_on = c.sent_on
        interview_on = c.interview_on
        interview_at = c.interview_at
        answered_on = c.answered_on
        contact_name = c.contact_name
        contact_email = c.contact_email
        note = c.note
    }

    public var valable: Bool { !Self.propre(organization).isEmpty }

    /// Seulement ce qui a changé depuis `avant` : le reste a pu changer sur le site.
    public func corps(depuis avant: SaisieCandidature) -> CorpsCandidature {
        func change(_ lire: (SaisieCandidature) -> String) -> String? {
            let nouveau = Self.propre(lire(self))
            return nouveau == lire(avant) ? nil : nouveau
        }
        var corps = CorpsCandidature(
            stage: stage == avant.stage ? nil : stage,
            sent_on: change { $0.sent_on?.description ?? "" },
            answered_on: change { $0.answered_on?.description ?? "" }
        )
        corps.organization = change(\.organization)
        corps.position = change(\.position)
        corps.link = change(\.link)
        corps.interview_on = change { $0.interview_on?.description ?? "" }
        corps.interview_at = change { $0.interview_at?.description ?? "" }
        corps.contact_name = change(\.contact_name)
        corps.contact_email = change(\.contact_email)
        corps.note = change(\.note)
        return corps
    }

    private static func propre(_ texte: String) -> String { texte.trimmingCharacters(in: .whitespacesAndNewlines) }
}
