import Foundation
import SurvolKit
import UIKit

/// `URLSession` sans cookie, sans cache sur le disque (exigence 13) et sans redirection : l'API n'en fait
/// pas, et le jeton ne doit partir vers aucune autre adresse.
struct TransportReseau: Transport {
    private let session: URLSession
    private let sursis: @MainActor @Sendable () -> any Sursis

    init(
        reglages: URLSessionConfiguration = .ephemeral,
        sursis: @escaping @MainActor @Sendable () -> any Sursis = { SursisDuSysteme() }
    ) {
        self.sursis = sursis
        reglages.urlCache = nil
        reglages.httpCookieStorage = nil
        reglages.httpShouldSetCookies = false
        session = URLSession(configuration: reglages, delegate: SansRedirection(), delegateQueue: nil)
    }

    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        // `/compte/…` : le mot de passe change aussi les jetons, et la suppression doit effacer l'iPhone ensuite.
        let chemin = r.url?.path() ?? ""
        guard chemin == "/app/jeton" || chemin.hasPrefix("/api/app/v1/compte/") else { return try await demander(r) }
        // Le serveur change le jeton dès qu'il reçoit la demande : verrouiller l'iPhone ne doit pas perdre la réponse.
        let sursis = await sursis()
        do {
            let reponse = try await demander(r)
            await sursis.rendre()
            return reponse
        } catch {
            await sursis.rendre()
            throw error
        }
    }

    private func demander(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        let (octets, reponse) = try await session.data(for: r)
        guard let http = reponse as? HTTPURLResponse else { throw URLError(.badServerResponse) }
        return (octets, http)
    }
}

/// Quelques secondes de plus en arrière-plan, demandées au système.
@MainActor
protocol Sursis: AnyObject, Sendable {
    func rendre()
}

@MainActor
private final class SursisDuSysteme: Sursis {
    private var tache = UIBackgroundTaskIdentifier.invalid

    init() {
        // Le système tue l'app si la tâche n'est pas rendue à la fin du délai.
        tache = UIApplication.shared.beginBackgroundTask(withName: "jeton") { [weak self] in self?.rendre() }
    }

    func rendre() {
        guard tache != .invalid else { return }
        UIApplication.shared.endBackgroundTask(tache)
        tache = .invalid
    }
}

final class SansRedirection: NSObject, URLSessionTaskDelegate {
    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest
    ) async -> URLRequest? {
        nil
    }
}
