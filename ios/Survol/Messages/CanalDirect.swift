import Foundation
import SurvolKit

/// Le canal en direct de la messagerie : un WebSocket, ouvert seulement quand l'app est à l'écran. Le jeton d'app part dans
/// l'en-tête, jamais dans l'adresse. Aucun cookie, aucun cache, aucune redirection, comme `TransportReseau`.
struct CanalDirect: Sendable {
    private let tache: URLSessionWebSocketTask

    private static let session: URLSession = {
        let reglages = URLSessionConfiguration.ephemeral
        reglages.urlCache = nil
        reglages.httpCookieStorage = nil
        reglages.httpShouldSetCookies = false
        return URLSession(configuration: reglages, delegate: SansRedirection(), delegateQueue: nil)
    }()

    /// `requete` : celle de `ClientAPI.requeteAuthentifiee`, en `https`. `nil` sinon : jamais le jeton en clair.
    init?(_ requete: URLRequest) {
        guard let requete = Self.enDirect(requete) else { return nil }
        tache = Self.session.webSocketTask(with: requete)
    }

    static func enDirect(_ requete: URLRequest) -> URLRequest? {
        guard let url = requete.url, var adresse = URLComponents(url: url, resolvingAgainstBaseURL: false), adresse.scheme == "https"
        else { return nil }
        adresse.scheme = "wss"
        var directe = requete
        directe.url = adresse.url
        return directe
    }

    /// Le code rendu à l'ouverture : 101, ou le refus (401, 404).
    var code: Int? { (tache.response as? HTTPURLResponse)?.statusCode }

    /// Rend la main quand le serveur ferme ; lève quand la connexion casse. Annuler la tâche ferme le canal.
    func ecouter(_ recevoir: @MainActor @Sendable (EvenementDirect) -> Void) async throws {
        defer { tache.cancel(with: .goingAway, reason: nil) }
        try await withTaskCancellationHandler {
            tache.resume()
            while true {
                let octets: Data
                switch try await tache.receive() {
                case .string(let texte): octets = Data(texte.utf8)
                case .data(let donnees): octets = donnees
                @unknown default: continue
                }
                // Un événement inconnu (serveur plus récent) se saute.
                guard let evenement = try? JSONDecoder().decode(EvenementDirect.self, from: octets) else { continue }
                if evenement == .fini { return }
                await recevoir(evenement)
            }
        } onCancel: {
            tache.cancel(with: .goingAway, reason: nil)
        }
    }

    /// « écrit… » : perdu sans dommage.
    func ecrit(dans conversation: Int) async {
        try? await tache.send(.string(#"{"type":"typing","conversation":\#(conversation)}"#))
    }
}
