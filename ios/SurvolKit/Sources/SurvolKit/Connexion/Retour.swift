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
    /// `GET /app/connexion?defi&etat&canal[&reauth=1]`, à ouvrir dans `ASWebAuthenticationSession`.
    public let url: URL

    /// Le schéma du retour, constante du serveur (`ASWebAuthenticationSession(callback: .customScheme(…))`).
    public static let schemeRetour = "dev.survol.app"

    /// `reauth` : la page demande une vraie reconnexion (avant de supprimer un compte sans mot de passe).
    public init?(base: URL, canal: Canal, reauth: Bool = false) {
        let p = PKCE()
        let etat = PKCE.aleatoire(octets: 16)
        var query = ["defi": p.defi, "etat": etat, "canal": canal.rawValue]
        if reauth { query["reauth"] = "1" }
        guard let url = ClientAPI.url(base, "/app/connexion", query) else { return nil }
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
