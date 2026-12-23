// Une séance de révision : ses fiches une par une, et les réponses qui attendent le réseau.

import Foundation

public struct SeanceFiches: Codable, Sendable, Hashable {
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

    /// Reprend la dernière réponse, `sait` étant ce qui avait été répondu : la fiche redevient la courante.
    public mutating func annuler(sait: Bool) {
        if sait, sues > 0 { sues -= 1 } else if !sait, aRevoir > 0 { aRevoir -= 1 }
    }

    /// Les fiches qui restent, dans leur version du jour ; `nil` retire la fiche. Celles déjà faites ne bougent pas.
    mutating func actualiser(_ version: (FicheSeance) -> FicheSeance?) {
        fiches = Array(fiches.prefix(faites)) + fiches.dropFirst(faites).compactMap(version)
    }

    /// Les numéros des fiches répondues.
    public var vues: Set<Int> { Set(fiches.prefix(faites).map(\.id)) }

    /// « 12 fiches revues : 9 sues, 3 à revoir. »
    public var bilan: String {
        let revues = faites > 1 ? "\(faites) fiches revues" : "\(faites) fiche revue"
        return "\(revues) : \(sues) \(sues > 1 ? "sues" : "sue"), \(aRevoir) à revoir."
    }
}

/// Une séance quittée en route : la même fiche, du même côté, avec le même compte.
public struct SeanceGardee: EnAttente {
    public let compte: Int
    /// L'espace où elle a commencé, et le jour : demain, les fiches à revoir ne sont plus les mêmes.
    public let espace: String
    public let jour: Jour
    public let seance: SeanceFiches
    public let retournee: Bool

    public var nom: String { "seance-\(compte)" }

    public init(compte: Int, espace: String, jour: Jour, seance: SeanceFiches, retournee: Bool) {
        self.compte = compte
        self.espace = espace
        self.jour = jour
        self.seance = seance
        self.retournee = retournee
    }

    /// Ce qu'il en reste ici et maintenant. `aFaire` : les fiches que le serveur attend encore ; une fiche supprimée ou déjà
    /// répondue ailleurs n'y est plus, une fiche corrigée y est dans sa nouvelle version. `nil` : rien à reprendre.
    public func reprise(espace: String, jour: Jour, aFaire: [FicheSeance]) -> SeanceGardee? {
        guard espace == self.espace, jour == self.jour else { return nil }
        let actuelles = Dictionary(aFaire.map { ($0.id, $0) }, uniquingKeysWith: { premiere, _ in premiere })
        var reste = seance
        reste.actualiser { ancienne in actuelles[ancienne.id].flatMap { $0.seen_at == ancienne.seen_at ? $0 : nil } }
        guard let courante = reste.courante else { return nil }
        return SeanceGardee(compte: compte, espace: espace, jour: jour, seance: reste, retournee: retournee && courante == seance.courante)
    }
}

/// « demain : 6 fiches » : quand reviennent les fiches qu'on vient de voir.
public struct RetourDeFiches: Sendable, Hashable, Identifiable {
    public let jour: Jour
    public let nombre: Int
    public var id: Int { jour.numero }

    /// `fiches` : lues après les réponses. Une échéance passée revient aujourd'hui.
    public static func parJour(_ fiches: [Fiche], vues: Set<Int>, aujourdhui: Jour) -> [RetourDeFiches] {
        let jours = fiches.filter { vues.contains($0.id) }.compactMap(\.due_on).map { max($0, aujourdhui) }
        return Dictionary(grouping: jours) { $0 }.map { RetourDeFiches(jour: $0.key, nombre: $0.value.count) }.sorted { $0.jour < $1.jour }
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

/// La dernière réponse d'une séance, gardée un instant pour qu'on puisse l'annuler : le serveur n'a pas d'annulation, et une
/// réponse déjà arrivée ne se corrige plus (une seule par `seen_at`). Elle est écrite sur l'iPhone avant tout, comme les
/// autres ; seule la mémoire de l'app la retient, et tant qu'elle y est, aucun envoi ne la prend. L'app tuée, la mémoire
/// repart vide : elle part avec les autres, rien ne se perd.
public final class ReponseRetenue: @unchecked Sendable {
    /// Celle de l'app : tous les envois la consultent.
    public static let partagee = ReponseRetenue()

    private let verrou = NSLock()
    private var reponse: ReponseFiche?

    public init() {}

    public func retient(_ r: ReponseFiche) -> Bool {
        verrou.lock(); defer { verrou.unlock() }
        return reponse == r
    }

    /// À faire avant d'écrire `r` sur le disque. La précédente est libérée : le prochain envoi la prend.
    public func retenir(_ r: ReponseFiche) {
        verrou.lock(); defer { verrou.unlock() }
        reponse = r
    }

    /// Annuler, après avoir effacé son fichier : rend la réponse retenue, partie nulle part, et ne la retient plus. `nil` si elle a été libérée.
    public func reprendre() -> ReponseFiche? {
        verrou.lock(); defer { verrou.unlock() }
        defer { reponse = nil }
        return reponse
    }

    /// Fin de la séance, app à l'arrière-plan, déconnexion : plus d'annulation, la réponse part comme les autres.
    public func liberer() {
        verrou.lock(); defer { verrou.unlock() }
        reponse = nil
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
    /// `retenue` : celle qu'une séance garde pour l'annuler ; elle reste sur le disque, et part quand elle est libérée.
    public func envoyer(client: ClientAPI, compte: Int, retenue: ReponseRetenue? = nil) async throws {
        for reponse in toutes(compte: compte) {
            // Relue avant chaque envoi : elle a pu être annulée pendant que la précédente attendait le serveur.
            if retenue?.retient(reponse) == true || !contient(reponse) { continue }
            do {
                let _: Vide = try await client.ecrire(
                    .post, "/revisions/cards/\(reponse.fiche)/answer", CorpsReponse(known: reponse.known, seen_at: reponse.seen_at)
                )
            } catch ErreurSurvol.refus(code: _, message: let message) where !message.contains("module coupé") {}
            oublierSiPareil(reponse)
        }
    }
}
