import Foundation
import SurvolKit

/// Le téléchargement d'un fichier vers un fichier du téléphone, en flux (jamais en mémoire : un fichier peut peser 2 Go).
/// `URLSession` sans cookie, sans cache sur le disque (exigence 13) et sans redirection : le jeton ne part vers aucune autre adresse.
enum TelechargeurFichiers {
    private static let session: URLSession = {
        let reglages = URLSessionConfiguration.ephemeral
        reglages.urlCache = nil
        reglages.httpCookieStorage = nil
        reglages.httpShouldSetCookies = false
        return URLSession(configuration: reglages, delegate: SansRedirection(), delegateQueue: nil)
    }()

    /// Rend le fichier reçu, dans un emplacement temporaire du système : l'appelant le déplace tout de suite.
    static func telecharger(_ client: ClientAPI, _ chemin: String) async throws -> URL {
        var apresRefus = false
        while true {
            let requete = try await client.requeteAuthentifiee(chemin, apresRefus: apresRefus)
            let resultat: (URL, URLResponse)
            do {
                resultat = try await session.download(for: requete)
            } catch is CancellationError {
                throw CancellationError()
            } catch let e as URLError where e.code == .cancelled {
                throw CancellationError()
            } catch {
                throw ErreurSurvol.horsLigne
            }
            let (temporaire, reponse) = resultat
            guard let http = reponse as? HTTPURLResponse else {
                try? FileManager.default.removeItem(at: temporaire)
                throw ErreurSurvol.illisible
            }
            switch http.statusCode {
            case 200..<300:
                return temporaire
            case 401 where !apresRefus:
                try? FileManager.default.removeItem(at: temporaire)
                apresRefus = true
            default:
                try? FileManager.default.removeItem(at: temporaire)
                throw erreur(http.statusCode)
            }
        }
    }

    private static func erreur(_ code: Int) -> ErreurSurvol {
        switch code {
        case 429, 500...: .indisponible("Survol est momentanément indisponible.")
        case 404: .refus(code: 404, message: "Ce fichier n’existe plus.")
        default: .refus(code: code, message: "Impossible de télécharger ce fichier.")
        }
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
