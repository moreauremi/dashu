import Foundation
import Testing

@testable import Survol

/// Le sursis en arrière-plan entoure la demande de jeton, et elle seule.
@MainActor
struct SursisTests {
    @Test(arguments: [("/app/jeton", 1), ("/api/app/v1/tasks", 0), ("/app/jeton?panne", 1)])
    func autourDuJeton(chemin: String, attendus: Int) async throws {
        let compteur = Compteur()
        let reglages = URLSessionConfiguration.ephemeral
        reglages.protocolClasses = [FauxReseau.self]
        let transport = TransportReseau(reglages: reglages) { compteur.pris += 1; return compteur }
        let requete = URLRequest(url: try #require(URL(string: "https://essai.invalid\(chemin)")))
        _ = try? await transport.envoyer(requete)
        #expect(compteur.pris == attendus)
        #expect(compteur.rendus == attendus)
    }

    private final class Compteur: Sursis {
        var pris = 0, rendus = 0
        func rendre() { rendus += 1 }
    }
}

private final class FauxReseau: URLProtocol, @unchecked Sendable {
    override static func canInit(with request: URLRequest) -> Bool { true }
    override static func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        guard let url = request.url, url.query() == nil,
              let reponse = HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil)
        else {
            client?.urlProtocol(self, didFailWithError: URLError(.networkConnectionLost))
            return
        }
        client?.urlProtocol(self, didReceive: reponse, cacheStoragePolicy: .notAllowed)
        client?.urlProtocolDidFinishLoading(self)
    }
    override func stopLoading() {}
}
