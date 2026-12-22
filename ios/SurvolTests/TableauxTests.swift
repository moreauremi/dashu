import SurvolKit
import Testing

@testable import Survol

@MainActor
struct TableauxTests {
    private func modele(_ transport: any Transport = TransportEssai()) async throws -> ModeleTableaux {
        let session = Session(
            serveur: try #require(URL(string: "https://essai.invalid")), transport: transport,
            coffre: CoffreMemoire(renouvellement: "essai"), cache: Cache(dossier: URL.temporaryDirectory.appending(path: UUID().uuidString))
        )
        let espaces = EspaceActif(session: session)
        await espaces.charger()
        let modele = ModeleTableaux(session: session, espaces: espaces)
        await modele.charger()
        return modele
    }

    @Test func creerOuvreToutDeSuite() async throws {
        let modele = try await modele()
        let avant = modele.tableaux.count
        await modele.creer()
        let neuf = try #require(modele.ouvert)
        #expect(neuf.title == "Sans titre")
        #expect(modele.tableaux.first?.id == neuf.id, "le dernier modifié d'abord")
        #expect(modele.tableaux.count == avant + 1)
        await modele.renommer(neuf.id, "  VLAN 10 ")
        #expect(modele.tableaux.first { $0.id == neuf.id }?.title == "VLAN 10")
        await modele.renommer(neuf.id, "   ")
        #expect(modele.tableaux.first { $0.id == neuf.id }?.title == "VLAN 10", "un titre vide ne remplace rien")
    }

    @Test func supprimerPuisAnnuler() async throws {
        let modele = try await modele()
        let premier = try #require(modele.tableaux.first)
        await modele.supprimer(premier)
        #expect(!modele.tableaux.contains { $0.id == premier.id })
        try #require(modele.avis?.action).faire()
        for _ in 0..<100 where !modele.tableaux.contains(where: { $0.id == premier.id }) { try await Task.sleep(for: .milliseconds(10)) }
        #expect(modele.tableaux.contains { $0.id == premier.id })
    }

    @Test func unRefusDefaitLeGeste() async throws {
        let transport = SansSuppression()
        let modele = try await modele(transport)
        let premier = try #require(modele.tableaux.first)
        await modele.supprimer(premier)
        #expect(modele.tableaux.contains { $0.id == premier.id })
        #expect(modele.avis?.sorte == .echec)
    }

    /// La page montre les textes des camarades : seule la forme prévue passe.
    @Test func lePontNeLitQueCeQuiEstPrevu() {
        #expect(MessageTableau(["type": "pret", "version": 1, "schema": 1]) == .pret(version: 1))
        #expect(MessageTableau(["type": "etat", "valeur": "lecture_seule", "fige": true]) == .etat(.lectureSeule, fige: true))
        #expect(MessageTableau(["type": "etat", "valeur": "autre", "fige": true]) == nil)
        #expect(MessageTableau(["type": "titre", "titre": "Plan"]) == .titre("Plan"))
        #expect(MessageTableau(["type": "titre", "titre": String(repeating: "a", count: 201)]) == nil)
        #expect(MessageTableau(["type": "selection", "texte": ""]) == .selection(""))
        #expect(MessageTableau(["type": "lien", "url": "javascript:alert(1)"]) == nil)
        #expect(MessageTableau(["type": "lien", "url": "https://exemple.fr"]) != nil)
        #expect(MessageTableau(["type": "clavier", "ouvert": true]) == nil)
        #expect(MessageTableau("pret") == nil)
    }
}

private struct SansSuppression: Transport {
    private let dedans = TransportEssai()
    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        if r.httpMethod == "DELETE" { throw URLError(.notConnectedToInternet) }
        return try await dedans.envoyer(r)
    }
}
