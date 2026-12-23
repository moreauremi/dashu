import Foundation
import SurvolKit
import Testing

@testable import Survol

@MainActor
struct MinuteurTests {
    /// Déconnecté pendant un geste, puis un autre compte connecté : le geste suivant ne part pas chez lui.
    @Test func lesGestesDUnCompteFermeSAbandonnent() async throws {
        let dossier = URL.temporaryDirectory.appending(path: UUID().uuidString)
        let transport = TransportCoupable()
        let session = Session(
            serveur: try #require(URL(string: "https://essai.invalid")), transport: transport, coffre: CoffreMemoire(renouvellement: "essai"),
            cache: Cache(dossier: dossier.appending(path: "cache")), brouillons: Brouillons(dossier: dossier.appending(path: "brouillons"))
        )
        defer { Systeme.suivre(nil) }
        let _: EtatMinuteur = try await session.client.ecrire(.post, "/minuteur/start", DepartMinuteur(minutes: 25, break_minutes: 5))
        let modele = ModeleMinuteur(session: session, espaces: EspaceActif(session: session))
        await modele.charger()
        try #require(modele.compteur != nil)

        transport.retenue = "POST /minuteur/pause"
        modele.faire(.pause)
        modele.faire(.stop)
        for _ in 0..<500 where !transport.journal.contains("POST /minuteur/pause") { try await Task.sleep(for: .milliseconds(10)) }
        #expect(transport.journal.contains("POST /minuteur/pause"))
        await session.client.deconnecter()
        try await session.client.connecter(code: "autre", verificateur: "v")
        transport.retenue = nil
        await modele.file?.value
        #expect(!transport.journal.contains("POST /minuteur/stop"), "« Arrêter » est parti chez le compte suivant")
        #expect(modele.avis == nil)
    }
}
