import Foundation
import SurvolKit

/// Signale chaque écriture réussie sur les tâches, l'agenda ou le minuteur : les rappels suivent sans que les écrans aient à y penser.
struct TransportTemoin: Transport {
    static let ecriture = Notification.Name("survol.ecriture")
    let interne: any Transport

    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        let (octets, reponse) = try await interne.envoyer(r)
        if (200..<300).contains(reponse.statusCode), Self.change(r) {
            await MainActor.run { NotificationCenter.default.post(name: Self.ecriture, object: nil) }
        }
        return (octets, reponse)
    }

    static func change(_ r: URLRequest) -> Bool {
        guard let methode = r.httpMethod, methode != "GET", let chemin = r.url?.path() else { return false }
        return ["/tasks", "/events", "/calendar", "/minuteur", "/settings/modules"].contains { chemin.hasPrefix("/api/app/v1\($0)") }
    }
}
