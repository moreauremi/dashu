import Foundation
import SurvolKit

/// `URLSession` sans cookie, sans cache sur le disque (exigence 13) et sans redirection : l'API n'en fait
/// pas, et le jeton ne doit partir vers aucune autre adresse.
struct TransportReseau: Transport {
    private let session: URLSession

    init() {
        let reglages = URLSessionConfiguration.ephemeral
        reglages.urlCache = nil
        reglages.httpCookieStorage = nil
        reglages.httpShouldSetCookies = false
        session = URLSession(configuration: reglages, delegate: SansRedirection(), delegateQueue: nil)
    }

    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        let (octets, reponse) = try await session.data(for: r)
        guard let http = reponse as? HTTPURLResponse else { throw URLError(.badServerResponse) }
        return (octets, http)
    }
}

private final class SansRedirection: NSObject, URLSessionTaskDelegate {
    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest
    ) async -> URLRequest? {
        nil
    }
}
