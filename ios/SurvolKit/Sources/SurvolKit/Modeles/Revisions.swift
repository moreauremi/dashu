// Révisions : `/revisions/decks`, `/revisions/cards`, `/revisions/session` (src/api/revisions.rs). 404 tant que le
// compte n'a pas allumé le module.

import Foundation

/// Un paquet de fiches, partagé avec les membres de son espace.
public struct Paquet: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var name: String
    public var space: String
    public var cards: Int
    /// Fiches à revoir aujourd'hui, et fiches jamais vues par ce compte.
    public var due: Int
    public var new: Int
    /// Déplacer et supprimer : le créateur du paquet ou le propriétaire de l'espace.
    public var can_manage: Bool
}

public struct Fiche: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public let deck: Int
    public var question: String
    public var answer: String
    /// 0 : ratée la dernière fois ; 1 à 5 : l'intervalle atteint ; `nil` : jamais vue.
    public var step: Int?
    public var due_on: Jour?
}

public struct FicheSeance: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    /// Le nom du paquet.
    public let deck: String
    public let question: String
    public let answer: String
    /// À renvoyer tel quel avec la réponse : deux envois n'avancent la fiche qu'une fois.
    public let seen_at: Int
}

extension FicheSeance {
    /// Une fiche de démonstration, qui n'est sur aucun serveur.
    public init(exemple question: String, reponse: String) { self.init(id: 0, deck: "Exemple", question: question, answer: reponse, seen_at: 0) }
}

/// `GET /revisions/session` : 50 fiches au plus, dans l'ordre de la séance.
public struct SeanceRevisions: Codable, Sendable, Hashable {
    public var due: Int
    public var new: Int
    public var cards: [FicheSeance]
}

public struct NouveauPaquet: Encodable, Sendable {
    public var name: String
    public var space: String
    public init(name: String, space: String) {
        self.name = name
        self.space = space
    }
}

/// Seuls les champs donnés changent. `space` déplace le paquet : c'est ainsi qu'on le partage.
public struct ModifPaquet: Encodable, Sendable {
    public var name: String?
    public var space: String?
    public init(name: String? = nil, space: String? = nil) {
        self.name = name
        self.space = space
    }
}

/// Créer une fiche, ou remplacer ses deux faces.
public struct TexteFiche: Encodable, Sendable {
    public var question: String
    public var answer: String
    public init(question: String, answer: String) {
        self.question = question
        self.answer = answer
    }
}
