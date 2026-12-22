// Une séance de révision : ses fiches une par une, et les réponses qui attendent le réseau.

import Foundation

public struct SeanceFiches: Sendable, Hashable {
    public private(set) var fiches: [FicheSeance]
    public private(set) var sues = 0
    public private(set) var aRevoir = 0

    public init(fiches: [FicheSeance]) { self.fiches = fiches }

    /// La fiche à montrer ; `nil` à la fin. Une fiche ratée revient à la séance suivante : le serveur n'accepte
    /// qu'une réponse par `seen_at`.
    public var courante: FicheSeance? { faites < fiches.count ? fiches[faites] : nil }
    public var faites: Int { sues + aRevoir }

    public mutating func repondre(sait: Bool) {
        guard courante != nil else { return }
        if sait { sues += 1 } else { aRevoir += 1 }
    }

    /// « 12 fiches revues : 9 sues, 3 à revoir. »
    public var bilan: String {
        let revues = faites > 1 ? "\(faites) fiches revues" : "\(faites) fiche revue"
        return "\(revues) : \(sues) \(sues > 1 ? "sues" : "sue"), \(aRevoir) à revoir."
    }
}

/// Une réponse que le serveur n'a peut-être pas encore. Ni la question ni la réponse de la fiche n'y sont.
public struct ReponseFiche: EnAttente, Hashable {
    /// Le compte qui a répondu : jamais envoyée depuis un autre.
    public let compte: Int
    public let fiche: Int
    public let seen_at: Int
    public let known: Bool

    public var nom: String { "\(compte)-\(fiche)" }

    public init(compte: Int, fiche: Int, seen_at: Int, known: Bool) {
        self.compte = compte
        self.fiche = fiche
        self.seen_at = seen_at
        self.known = known
    }
}

private struct CorpsReponse: Encodable, Sendable { let known: Bool; let seen_at: Int }

public typealias ReponsesEnAttente = FileEnAttente<ReponseFiche>

extension FileEnAttente where Element == ReponseFiche {
    /// Les fiches d'une séance (peut-être une copie) auxquelles ce compte n'a pas déjà répondu.
    public func restantes(_ fiches: [FicheSeance], compte: Int) -> [FicheSeance] {
        let faites = Dictionary(toutes(compte: compte).map { ($0.fiche, $0.seen_at) }, uniquingKeysWith: { premier, _ in premier })
        return fiches.filter { faites[$0.id] != $0.seen_at }
    }

    /// Envoie ce qui attend. Renvoyer est sans danger : le serveur ignore un `seen_at` déjà répondu. Une fiche
    /// supprimée s'oublie ; réseau coupé, serveur fermé, lecture seule ou module éteint : tout reste, et l'erreur remonte.
    public func envoyer(client: ClientAPI, compte: Int) async throws {
        for reponse in toutes(compte: compte) {
            do {
                let _: Vide = try await client.ecrire(
                    .post, "/revisions/cards/\(reponse.fiche)/answer", CorpsReponse(known: reponse.known, seen_at: reponse.seen_at)
                )
            } catch ErreurSurvol.refus(code: _, message: let message) where !message.contains("module coupé") {}
            oublierSiPareil(reponse)
        }
    }
}
