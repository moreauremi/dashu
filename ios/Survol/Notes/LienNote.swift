import Foundation

/// Où mène un lien écrit dans une note. Un camarade a pu l'écrire : hors de cette liste, rien ne s'ouvre
/// (`tel:`, `sms:`, `file:`, le schéma de l'app…).
enum LienNote: Equatable {
    /// Une autre note : elle s'ouvre dans l'app.
    case note(Int)
    /// Une page `https` ou `http` : Safari, après un geste.
    case web(URL)
    /// Une adresse e-mail : après confirmation.
    case courriel(URL)

    init?(_ adresse: URL, serveur: URL) {
        guard let adresse = URL(string: adresse.absoluteString, relativeTo: serveur)?.absoluteURL else { return nil }
        switch adresse.scheme?.lowercased() {
        case "https", "http":
            guard adresse.host() != nil else { return nil }
            // Une autorisation ne se donne jamais depuis une note : un camarade pourrait y glisser la sienne.
            // Seul l'hôte compte : `http` finit en `https`.
            if adresse.host()?.lowercased() == serveur.host()?.lowercased(), Self.autorise(adresse) { return nil }
            if adresse.memeOrigine(que: serveur), let id = Self.numero(adresse.pathComponents) {
                self = .note(id)
            } else {
                self = .web(adresse)
            }
        case "mailto":
            self = .courriel(adresse)
        default:
            return nil
        }
    }

    private static func autorise(_ adresse: URL) -> Bool {
        let chemin = adresse.pathComponents.filter { $0 != "/" }
        return chemin.contains("..") || ["app", "oauth"].contains(chemin.first?.lowercased() ?? "")
    }

    /// `/notes/12` ou `/e/ecole/notes/12`.
    private static func numero(_ chemin: [String]) -> Int? {
        let morceaux = chemin.filter { $0 != "/" }
        let fin = morceaux.first == "e" ? Array(morceaux.dropFirst(2)) : morceaux
        return fin.count == 2 && fin[0] == "notes" ? Int(fin[1]) : nil
    }
}

extension URL {
    func memeOrigine(que autre: URL) -> Bool {
        scheme?.lowercased() == autre.scheme?.lowercased() && host()?.lowercased() == autre.host()?.lowercased() && port == autre.port
    }
}
