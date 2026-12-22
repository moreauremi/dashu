import CryptoKit
import Foundation

/// Une demande de connexion : le secret PKCE (RFC 7636) et l'état, tirés au hasard à chaque essai.
struct DemandeConnexion {
    /// Le retour n'est pas celui de cette demande : on n'échange rien.
    struct RetourRefuse: Error {}

    static let schema = "dev.survol.app"

    let verificateur: String
    let etat: String

    init(verificateur: String = DemandeConnexion.aleatoire(), etat: String = DemandeConnexion.aleatoire()) {
        self.verificateur = verificateur
        self.etat = etat
    }

    /// La page de Survol à ouvrir dans la fenêtre du système.
    func adresse(serveur: URL) -> URL {
        serveur.appending(path: "app/connexion").appending(queryItems: [
            URLQueryItem(name: "defi", value: defi),
            URLQueryItem(name: "etat", value: etat),
            URLQueryItem(name: "canal", value: Self.canal),
        ])
    }

    /// Le code du retour `dev.survol.app:/retour?code&etat`, si tout correspond exactement.
    func code(dans retour: URL) throws -> String {
        guard let morceaux = URLComponents(url: retour, resolvingAgainstBaseURL: false),
              morceaux.scheme == Self.schema, (morceaux.host ?? "").isEmpty, morceaux.path == "/retour",
              let champs = morceaux.queryItems,
              champs.filter({ $0.name == "etat" }).map(\.value) == [etat],
              case let codes = champs.filter({ $0.name == "code" }).compactMap(\.value),
              codes.count == 1, let code = codes.first, !code.isEmpty
        else { throw RetourRefuse() }
        return code
    }

    var defi: String { Self.base64URL(Data(SHA256.hash(data: Data(verificateur.utf8)))) }

    /// 32 octets du générateur sûr du système : 43 caractères.
    static func aleatoire() -> String {
        base64URL(SymmetricKey(size: .bits256).withUnsafeBytes { Data($0) })
    }

    private static func base64URL(_ octets: Data) -> String {
        octets.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    /// Le serveur choisit les moyens de connexion montrés selon le canal.
    private static var canal: String {
        #if DEBUG
        "essai"
        #else
        "store"
        #endif
    }
}
