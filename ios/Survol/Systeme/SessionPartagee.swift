import Foundation
import SurvolKit

extension Session {
    /// La seule session du processus, pour l'écran comme pour Siri. Deux `ClientAPI` renouvelleraient chacun leur jeton,
    /// et le serveur prendrait le second pour un vol.
    static let partagee = Session.ouvrir()
}

extension ClientAPI {
    /// La dernière valeur d'une lecture : la réponse du serveur, ou la copie de l'app sans réseau.
    nonisolated func derniere<T: Codable & Sendable>(_ chemin: String, _ query: [String: String] = [:]) async throws -> Lu<T> {
        let flux: AsyncThrowingStream<Lu<T>, Error> = lire(chemin, query)
        var recue: Lu<T>?
        for try await lu in flux { recue = lu }
        // Un flux qui finit sans rien donner a été annulé.
        guard let recue else { throw CancellationError() }
        return recue
    }

    /// L'agenda des deux semaines qui viennent, sans doublon entre deux mois.
    nonisolated func agendaProche(depuis jour: Jour) async throws -> (evenements: [Evenement], horsLigne: Bool) {
        var vus = Set<String>()
        var evenements: [Evenement] = []
        var horsLigne = false
        for grille in Agenda.grilles(depuis: jour) {
            let lu: Lu<[Evenement]> = try await derniere(
                "/calendar", ["from": grille.debut.description, "to": grille.fin.description]
            )
            horsLigne = horsLigne || lu.horsLigne
            evenements += lu.valeur.filter { vus.insert($0.id).inserted }
        }
        return (evenements, horsLigne)
    }

    /// Les espaces archivés : l'API rend encore leurs cours et leurs tâches, l'app les cache.
    nonisolated func espacesVisibles() async throws -> [Espace] {
        let lu: Lu<[Espace]> = try await derniere("/spaces")
        return lu.valeur.filter { !$0.archived }
    }

    /// « Maths, demain à 8 h 15 (B204). »
    nonisolated func phraseDuProchainCours() async throws -> String {
        let maintenant = Date()
        let agenda = try await agendaProche(depuis: Paris.jour(maintenant))
        let visibles = Set(try await espacesVisibles().map(\.slug))
        let phrase = Agenda.phrase(parmi: agenda.evenements.filter { visibles.contains($0.space) }, maintenant: maintenant)
        return agenda.horsLigne ? "\(phrase) Sans réseau : c’est la dernière version connue." : phrase
    }
}
