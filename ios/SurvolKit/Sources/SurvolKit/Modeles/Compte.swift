// Le compte et ses appareils : `/compte…`, `/appareils` (src/appli/compte.rs, ios/ARCHITECTURE.md § 2.5).

import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// `GET /compte`.
public struct CompteSurvol: Codable, Sendable, Hashable {
    /// `nil` pour un réglage qui n'est pas à montrer pour ce compte.
    public struct Visibilite: Codable, Sendable, Hashable {
        public var trouvable: Bool
        public var photo_annuaire: Bool?
        public var messages_lus: Bool?
    }

    public var nom_utilisateur: String?
    /// `nil` : tout de suite.
    public var nom_modifiable_le: Horodatage?
    public var visibilite: Visibilite
}

/// `GET /appareils`.
public struct Appareil: Codable, Sendable, Hashable, Identifiable {
    public let id: String
    /// `telephone` (l'app) ou `navigateur`.
    public let sorte: String
    public let nom: String
    public let courant: Bool
    public let cree_le: Horodatage
    public let vu_le: Horodatage
}

/// Ce que `GET /moi` dit pour prouver qui est là : le numéro du compte, et s'il a un mot de passe.
public struct Titulaire: Codable, Sendable, Hashable {
    public let id: Int
    public let a_mot_de_passe: Bool
}

/// `POST /compte/suppression` : `compte` est celui affiché ; sans mot de passe pour un compte qui n'en a pas.
public struct CorpsSuppression: Encodable, Sendable {
    let compte: Int
    let mot_de_passe: String?

    public init(compte: Int, motDePasse: String? = nil) {
        self.compte = compte
        mot_de_passe = motDePasse
    }
}

/// Un refus du serveur sur le compte : son code, sa phrase, et l'attente demandée par un 429 (`Retry-After`, en secondes).
public struct RefusCompte: Error, Equatable, Sendable {
    public let code: Int
    public let message: String
    public let attente: Int?

    public init(code: Int, message: String, attente: Int? = nil) {
        self.code = code
        self.message = message
        self.attente = attente
    }

    init(code: Int, attente: Int?, octets: Data) {
        let message = (try? JSONDecoder().decode(ClientAPI.CorpsErreur.self, from: octets))?.error
        self.init(code: code, message: message ?? (code == 404 ? Self.pasEncore : "Survol a refusé (erreur \(code))."), attente: attente)
    }

    init(_ reponse: HTTPURLResponse, _ octets: Data) {
        self.init(code: reponse.statusCode, attente: reponse.attente, octets: octets)
    }

    /// Une page que le serveur ne connaît pas : l'app est en avance sur lui.
    static let pasEncore = "Le serveur de Survol ne propose pas encore ce réglage à l’app. Il arrivera avec sa prochaine mise à jour."

    /// Ce qu'on dit à la personne.
    public var phrase: String {
        switch code {
        case 429:
            guard let attente, attente > 0 else { return "Trop d’essais. Réessaie dans quelques minutes." }
            return attente <= 60 ? "Trop d’essais. Réessaie dans une minute." : "Trop d’essais. Réessaie dans \((attente + 59) / 60) minutes."
        case 500...: return "Survol est momentanément indisponible. Réessaie dans un instant."
        case 404 where message == ErreurSurvol.messageRouteInconnue: return ErreurSurvol.phraseRouteInconnue
        default: return message
        }
    }
}

extension HTTPURLResponse {
    /// `Retry-After`, en secondes.
    var attente: Int? { value(forHTTPHeaderField: "Retry-After").flatMap { Int($0) } }
}

/// Les règles du serveur sur un nouveau mot de passe, dites avant l'envoi.
public enum NouveauMotDePasse {
    /// `password::MIN_LENGTH` ; le serveur compte les points de code.
    public static let minimum = 12

    /// Ce qui manque encore, ou `nil` si tout est prêt.
    public static func manque(actuel: String, nouveau: String, confirmation: String) -> String? {
        if actuel.isEmpty { return "Entre ton mot de passe actuel." }
        if nouveau.unicodeScalars.count < minimum { return "Le nouveau mot de passe fait au moins \(minimum) caractères." }
        if nouveau != confirmation { return "Les deux nouveaux mots de passe ne sont pas les mêmes." }
        return nil
    }
}
