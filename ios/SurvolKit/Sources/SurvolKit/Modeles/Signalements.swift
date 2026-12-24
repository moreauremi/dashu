// Signaler et bloquer : `/reports` et `/blocks` (src/api/signalements.rs, ARCHITECTURE.md § 6.1). 404 partout tant que c'est
// éteint sur le serveur.

import Foundation

public struct MotifSignalement: Codable, Sendable, Hashable, Identifiable {
    public let id: String
    public var label: String
}

/// Ce qu'on signale. Une note ou un espace se signalent encore sur le site.
public struct CibleSignalement: Sendable, Hashable, Identifiable {
    public enum Genre: String, Sendable { case person, message, conversation }

    public let genre: Genre
    /// Numéro du compte, du message ou de la conversation.
    public let numero: Int
    public var id: String { "\(genre.rawValue)-\(numero)" }

    public init(_ genre: Genre, _ numero: Int) {
        self.genre = genre
        self.numero = numero
    }
}

/// À lire en entier avant d'accepter que l'école lise le signalement : les mots du serveur, montrés tels quels.
public struct AccordEcole: Codable, Sendable, Hashable {
    public var title: String
    public var paragraphs: [String]
    public var agree: String
}

public struct RefusSignalement: Codable, Sendable, Hashable, Error {
    public var error: String
    /// Rien n'est enregistré : il manque l'accord de la personne.
    public var school_reads: AccordEcole?
}

/// Ce que la personne remplit. L'accord ne part que si le serveur l'a demandé et qu'elle a coché la case.
public struct FormulaireSignalement: Sendable, Equatable {
    public let cible: CibleSignalement
    public var motif = ""
    public var texte = ""
    public var prevenirLEcole = false
    public var accord = false
    public private(set) var refus: RefusSignalement?

    public init(_ cible: CibleSignalement) { self.cible = cible }

    public var pret: Bool { !motif.isEmpty && (refus?.school_reads == nil || accord) }

    /// Un nouveau texte à lire : la case n'est jamais cochée d'avance.
    public mutating func recevoir(_ refus: RefusSignalement) {
        accord = false
        // Un refus simple après l'accord (texte trop long) ne fait pas oublier que c'est l'école qui lira.
        self.refus = RefusSignalement(error: refus.error, school_reads: refus.school_reads ?? self.refus?.school_reads)
    }

    var corps: Corps {
        Corps(type: cible.genre.rawValue, id: cible.numero, reason: motif, text: texte.trimmingCharacters(in: .whitespacesAndNewlines),
              notify_school: prevenirLEcole, school_reads: refus?.school_reads != nil && accord ? true : nil)
    }

    struct Corps: Encodable {
        let type: String
        let id: Int
        let reason: String
        let text: String
        let notify_school: Bool
        let school_reads: Bool?
    }
}

/// Un signalement déjà fait : des textes prêts à afficher.
public struct SuiviSignalement: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var target: String
    public var reason: String
    public var date: String
    public var status: String
}

public struct PersonneBloquee: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var name: String
}

/// `GET /blocks/{user}` : ce que bloquer changerait.
public struct BlocageAVenir: Codable, Sendable, Hashable {
    public struct Espaces: Codable, Sendable, Hashable {
        /// Les miens : l'autre en sort.
        public var mine: [String]
        /// Les siens : j'en sors.
        public var theirs: [String]
        public var unchanged: [String]
    }

    public var name: String
    public var spaces: Espaces
}

extension ClientAPI {
    /// Lève `RefusSignalement` sur un 400, avec l'accord à demander s'il y en a un.
    public func signaler(_ formulaire: FormulaireSignalement) async throws {
        guard let octets = try? JSONEncoder().encode(formulaire.corps) else { throw ErreurSurvol.illisible }
        let (code, reponse) = try await envoyerOctets(.post, "/reports", [:], octets, type: "application/json")
        if (200..<300).contains(code) { return }
        if code == 400, let refus = try? JSONDecoder().decode(RefusSignalement.self, from: reponse) { throw refus }
        throw Self.erreur(code, reponse)
    }
}
