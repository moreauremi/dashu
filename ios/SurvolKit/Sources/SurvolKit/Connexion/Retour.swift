// La demande de connexion et la lecture de son retour (`dev.survol.app:/retour?code&etat`).

import Foundation

public enum Canal: String, Sendable { case essai, store }

public enum ErreurConnexion: Error, Equatable {
    /// L'`etat` du retour n'est pas celui de la demande : une autre app imite Survol, ou un vieux retour. On ne fait rien.
    case etatInvalide
    case codeAbsent
    /// Le serveur a refusé ou l'utilisateur a annulé (`error=…`).
    case refuse(String)
}

public struct DemandeConnexion: Sendable {
    public let pkce: PKCE
    public let etat: String
    /// `GET /app/connexion?defi&etat&canal`, à ouvrir dans `ASWebAuthenticationSession`.
    public let url: URL

    /// Le schéma du retour, constante du serveur (`ASWebAuthenticationSession(callback: .customScheme(…))`).
    public static let schemeRetour = "dev.survol.app"

    public init?(base: URL, canal: Canal) {
        let p = PKCE()
        let etat = PKCE.aleatoire(octets: 16)
        guard let url = ClientAPI.url(base, "/app/connexion", ["defi": p.defi, "etat": etat, "canal": canal.rawValue]) else { return nil }
        self.pkce = p
        self.etat = etat
        self.url = url
    }

    /// Le code du retour, après avoir vérifié l'`etat`.
    public func code(retour: URL) throws -> String {
        let items = URLComponents(url: retour, resolvingAgainstBaseURL: false)?.queryItems ?? []
        func valeur(_ nom: String) -> String? { items.first { $0.name == nom }?.value }
        if let e = valeur("error") { throw ErreurConnexion.refuse(e) }
        guard valeur("etat") == etat else { throw ErreurConnexion.etatInvalide }
        guard let c = valeur("code"), !c.isEmpty else { throw ErreurConnexion.codeAbsent }
        return c
    }
}
