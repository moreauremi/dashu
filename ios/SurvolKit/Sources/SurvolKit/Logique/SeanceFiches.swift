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
public struct ReponseFiche: Codable, Sendable, Hashable {
    /// Le compte qui a répondu : jamais envoyée depuis un autre.
    public let compte: Int
    public let fiche: Int
    public let seen_at: Int
    public let known: Bool

    public init(compte: Int, fiche: Int, seen_at: Int, known: Bool) {
        self.compte = compte
        self.fiche = fiche
        self.seen_at = seen_at
        self.known = known
    }
}

/// Les réponses en attente, un fichier par fiche. Le dossier survit à une session expirée, pas à « Se déconnecter ».
public struct ReponsesEnAttente: Sendable {
    public let dossier: URL

    public init(dossier: URL) { self.dossier = dossier }

    private func fichier(_ r: ReponseFiche) -> URL { dossier.appendingPathComponent("\(r.compte)-\(r.fiche).json") }

    public func garder(_ reponse: ReponseFiche) throws {
        try FileManager.default.createDirectory(at: dossier, withIntermediateDirectories: true)
        try JSONEncoder().encode(reponse).write(to: fichier(reponse), options: Cache.options)
    }

    public func toutes(compte: Int) -> [ReponseFiche] {
        let fichiers = (try? FileManager.default.contentsOfDirectory(at: dossier, includingPropertiesForKeys: nil)) ?? []
        return fichiers.compactMap(Self.lire).filter { $0.compte == compte }.sorted { $0.fiche < $1.fiche }
    }

    private static func lire(_ fichier: URL) -> ReponseFiche? {
        (try? Data(contentsOf: fichier)).flatMap { try? JSONDecoder().decode(ReponseFiche.self, from: $0) }
    }

    public func effacerTout() { try? FileManager.default.removeItem(at: dossier) }

    /// Les fiches d'une séance (peut-être une copie) auxquelles ce compte n'a pas déjà répondu.
    public func restantes(_ fiches: [FicheSeance], compte: Int) -> [FicheSeance] {
        let faites = Dictionary(toutes(compte: compte).map { ($0.fiche, $0.seen_at) }, uniquingKeysWith: { premier, _ in premier })
        return fiches.filter { faites[$0.id] != $0.seen_at }
    }

    private struct Corps: Encodable, Sendable { let known: Bool; let seen_at: Int }

    /// Envoie ce qui attend. Renvoyer est sans danger : le serveur ignore un `seen_at` déjà répondu. Une fiche
    /// supprimée s'oublie ; réseau coupé, serveur fermé, lecture seule ou module éteint : tout reste, et l'erreur remonte.
    public func envoyer(client: ClientAPI, compte: Int) async throws {
        for reponse in toutes(compte: compte) {
            do {
                let _: Vide = try await client.ecrire(
                    .post, "/revisions/cards/\(reponse.fiche)/answer", Corps(known: reponse.known, seen_at: reponse.seen_at)
                )
            } catch ErreurSurvol.refus(code: _, message: let message) where !message.contains("module coupé") {}
            // Une réponse plus récente a pu prendre sa place pendant l'envoi.
            if Self.lire(fichier(reponse)) == reponse { try? FileManager.default.removeItem(at: fichier(reponse)) }
        }
    }
}
