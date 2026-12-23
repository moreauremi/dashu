import Foundation
import SurvolKit
import Testing

@testable import Survol

/// Un fichier glissé dans un dossier : il y va, il en revient, et un refus le laisse où il était.
@MainActor
struct FichiersTests {
    private let racine = Lieu(espace: "ecole", dossier: nil)

    private func ouvrir() async throws -> (ModeleFichiers, Session) {
        let session = Session(
            serveur: try #require(URL(string: "https://essai.invalid")), transport: TransportEssai(), coffre: CoffreMemoire(renouvellement: "essai"),
            cache: Cache(dossier: URL.temporaryDirectory.appending(path: UUID().uuidString)), essai: true
        )
        let modele = ModeleFichiers(session: session)
        await modele.chargerTout(racine)
        return (modele, session)
    }

    private func ids(_ modele: ModeleFichiers) -> [Int] { modele.fichiers(de: racine, tri: .nom).map(\.id) }

    @Test func rangerPuisAnnuler() async throws {
        let (modele, _) = try await ouvrir()
        let avant = modele.fichiers(de: racine, tri: .nom)
        let glisses = Array(avant.prefix(2))
        let cours = try #require(modele.arbre.dossier(1))
        await modele.ranger(glisses, dans: cours)
        #expect(ids(modele) == avant.dropFirst(2).map(\.id))
        #expect(modele.avis?.texte == "2 fichiers rangés dans « Cours »")
        try #require(modele.avis?.action).faire()
        for _ in 0..<500 where ids(modele).count < avant.count { try await Task.sleep(for: .milliseconds(10)) }
        #expect(ids(modele) == avant.map(\.id))
    }

    @Test func unDossierSupprimeEntreTempsNePrendRien() async throws {
        let (modele, session) = try await ouvrir()
        let avant = ids(modele)
        let cours = try #require(modele.arbre.dossier(1))
        try await session.client.supprimer("/folders/1")
        let fichier = try #require(modele.fichiers(de: racine, tri: .nom).first)
        await modele.ranger([fichier], dans: cours)
        #expect(ids(modele) == avant)
        #expect(modele.avis?.sorte == .echec)
        #expect(modele.arbre.dossier(1) == nil, "la liste ne montre plus le dossier")
    }

    /// Le deuxième n'existe plus au serveur : l'avis compte celui qui est passé, et « Annuler » ne remet que lui.
    @Test func unRefusEnRouteRemetCeuxDejaRanges() async throws {
        let (modele, session) = try await ouvrir()
        let avant = modele.fichiers(de: racine, tri: .nom)
        let glisses = Array(avant.prefix(3))
        try #require(glisses.count == 3)
        let cours = try #require(modele.arbre.dossier(1))
        try await session.client.supprimer("/files/\(glisses[1].id)")
        await modele.ranger(glisses, dans: cours)
        #expect(ids(modele) == avant.dropFirst().map(\.id), "le premier est rangé, les autres n'ont pas bougé")
        let avis = try #require(modele.avis)
        #expect(avis.sorte == .echec)
        #expect(avis.texte.hasPrefix("1 fichier rangé sur 3. "))
        #expect(avis.action?.titre == "Annuler")
        try #require(avis.action).faire()
        for _ in 0..<500 where ids(modele).count < avant.count { try await Task.sleep(for: .milliseconds(10)) }
        #expect(ids(modele) == avant.map(\.id))
    }

    @Test func seulsNosFichiersSeDeposent() {
        #expect(FichierGlisse.id(FichierGlisse.texte(12)) == 12)
        #expect(FichierGlisse.id(TacheGlissee.texte(12)) == nil)
        #expect(FichierGlisse.id("survol-fichier:abc") == nil)
    }
}
