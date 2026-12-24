// Les messages pas encore confirmés par le serveur, et ce qui s'écrit dans chaque conversation. Gardée dans un fichier par
// compte. La clé d'un envoi est tirée une fois et ne change plus : renvoyé après une coupure, il ne fait pas de doublon.

import Foundation

public struct EnvoiMessage: Codable, Sendable, Hashable, Identifiable {
    public enum Etat: String, Codable, Sendable { case attend, enCours, echec }

    public let key: String
    public let conversation: Int
    public let text: String
    public let reply_to: CitationMessage?
    /// L'instant de l'envoi, en secondes Unix.
    public let at: Int?
    public internal(set) var etat: Etat
    /// Ce que le serveur a répondu en refusant ; `nil` : pas de réseau, l'app réessaie seule.
    public internal(set) var refus: String?
    public var id: String { key }
}

public struct FileMessages: Codable, Sendable, Equatable {
    public private(set) var envois: [EnvoiMessage] = []
    private var brouillons: [Int: String] = [:]

    public init() {}

    public var vide: Bool { envois.isEmpty && brouillons.isEmpty }

    public func envois(dans conversation: Int) -> [EnvoiMessage] { envois.filter { $0.conversation == conversation } }

    // MARK: Brouillons

    public func brouillon(_ conversation: Int) -> String { brouillons[conversation] ?? "" }

    public mutating func noter(brouillon: String, _ conversation: Int) {
        brouillons[conversation] = brouillon.isEmpty ? nil : brouillon
    }

    // MARK: Envoyer, un à la fois et dans l'ordre

    public mutating func ajouter(_ texte: String, a conversation: Int, reponse: CitationMessage?, cle: String = UUID().uuidString, le date: Date = Date()) {
        envois.append(EnvoiMessage(key: cle, conversation: conversation, text: texte, reply_to: reponse,
                                   at: Int(date.timeIntervalSince1970), etat: .attend, refus: nil))
    }

    /// Le prochain à envoyer, marqué en cours ; `nil` si rien n'attend, ou si l'un d'eux est déjà parti.
    public mutating func suivant() -> EnvoiMessage? {
        guard !envois.contains(where: { $0.etat == .enCours }), let i = envois.firstIndex(where: { $0.etat == .attend }) else { return nil }
        envois[i].etat = .enCours
        return envois[i]
    }

    public func contient(_ cle: String) -> Bool { envois.contains { $0.key == cle } }

    /// Le serveur l'a, ou la personne y renonce.
    public mutating func retirer(_ cle: String) { envois.removeAll { $0.key == cle } }

    /// Le serveur a dit non : il attend une décision, et les suivants partent.
    public mutating func refuser(_ cle: String, _ raison: String) {
        guard let i = envois.firstIndex(where: { $0.key == cle }) else { return }
        envois[i].etat = .echec
        envois[i].refus = raison
    }

    /// Pas de réponse : tout s'arrête, pour rester dans l'ordre.
    public mutating func couper() {
        for i in envois.indices where envois[i].etat != .echec { envois[i].etat = .echec }
    }

    /// Le réseau est revenu, ou l'app s'ouvre : tout ce qui n'a pas été refusé repart. Jamais pendant un envoi.
    public mutating func relancer() {
        for i in envois.indices where envois[i].etat == .echec && envois[i].refus == nil { envois[i].etat = .attend }
    }

    public mutating func renvoyer(_ cle: String) {
        guard let i = envois.firstIndex(where: { $0.key == cle && $0.etat == .echec }) else { return }
        envois[i].etat = .attend
        envois[i].refus = nil
    }

    /// L'attente avant le n-ième nouvel essai : de `base` à 30 secondes, étalée pour que tous les téléphones ne reviennent
    /// pas ensemble. `hasard` : de 0 à 1.
    public static func attente(essai: Int, base: Double, hasard: Double) -> Double {
        min(30, base * pow(2, Double(min(essai, 10)))) * (0.5 + hasard / 2)
    }
}
