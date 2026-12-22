// Les signatures partagées de ios/ARCHITECTURE.md § 5.4 (figées).

import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

public protocol Transport: Sendable {
    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse)
}

/// Les deux entrées du trousseau : le jeton de renouvellement, et celui qu'il reste à révoquer après une déconnexion.
public enum Entree: String, Sendable { case renouvellement, aRevoquer }

/// Le trousseau (l'app l'injecte).
public protocol Coffre: Sendable {
    func lire(_ e: Entree) throws -> String?
    func ecrire(_ jeton: String?, _ e: Entree) throws
}

extension Coffre {
    /// Les jetons à révoquer, un par ligne : deux déconnexions sans réseau ne s'écrasent pas.
    var aRevoquer: [String] {
        ((try? lire(.aRevoquer)) ?? nil)?.split(separator: "\n").map(String.init) ?? []
    }

    public func mettreARevoquer(_ jeton: String) throws {
        let attente = try lire(.aRevoquer)?.split(separator: "\n").map(String.init) ?? []
        guard !attente.contains(jeton) else { return }
        try ecrire((attente + [jeton]).joined(separator: "\n"), .aRevoquer)
    }

    func oublierRevoque(_ jeton: String) throws {
        let reste = aRevoquer.filter { $0 != jeton }
        try ecrire(reste.isEmpty ? nil : reste.joined(separator: "\n"), .aRevoquer)
    }
}

public enum Methode: String, Sendable { case post = "POST", patch = "PATCH", put = "PUT" }

public struct Lu<T: Sendable>: Sendable {
    public let valeur: T
    public let date: Date
    public let horsLigne: Bool

    public init(valeur: T, date: Date, horsLigne: Bool) {
        self.valeur = valeur
        self.date = date
        self.horsLigne = horsLigne
    }
}

public enum ErreurSurvol: Error, Equatable {
    /// Le renouvellement est refusé (`invalid_grant`) ou il n'y a plus de jeton : seul cas où l'app se déconnecte.
    case deconnecte
    /// Réseau absent ou coupé, ou trousseau momentanément illisible.
    case horsLigne
    /// 429 (trop de demandes), 503 (app coupée côté serveur) ou 5xx : le message du serveur. Ne déconnecte jamais.
    case indisponible(String)
    /// 403 d'un compte dont l'essai est fini.
    case lectureSeule(String)
    /// 409.
    case conflit
    /// Tout autre refus du serveur, avec son message en français.
    case refus(code: Int, message: String)
    /// Réponse que le modèle ne sait pas lire.
    case illisible
}

/// La demande est partie et la réponse n'est pas venue (`ClientAPI.creer`).
public struct EnvoiIncertain: Error {}

extension ErreurSurvol {
    /// Ce que répond un serveur plus ancien que l'app (`unknown_route`, src/api/mod.rs).
    /// raccourci : reconnu à son message ; un code à lui serait plus sûr.
    static let messageRouteInconnue = "route d'API inconnue"

    /// La partie elle-même manque sur le serveur : ce n'est pas un élément supprimé ni un accès retiré.
    public var routeInconnue: Bool { self == .refus(code: 404, message: Self.messageRouteInconnue) }

    public static let phraseRouteInconnue = "Cette partie n’est pas encore disponible sur ton serveur."
}

/// Corps vide : `{}`.
public struct Vide: Codable, Sendable { public init() {} }

#if DEBUG
/// Coffre en mémoire : mode `-essai` et tests. Jamais en version livrée.
public final class CoffreMemoire: Coffre, @unchecked Sendable {
    private let verrou = NSLock()
    private var valeurs: [Entree: String] = [:]

    public init(renouvellement: String? = nil) { valeurs[.renouvellement] = renouvellement }

    public func lire(_ e: Entree) throws -> String? {
        verrou.lock(); defer { verrou.unlock() }
        return valeurs[e]
    }

    public func ecrire(_ jeton: String?, _ e: Entree) throws {
        verrou.lock(); defer { verrou.unlock() }
        valeurs[e] = jeton
    }
}
#endif
