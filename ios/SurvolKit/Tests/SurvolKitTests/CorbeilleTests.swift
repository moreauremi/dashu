import Foundation
import Testing
@testable import SurvolKit

@Suite struct CorbeilleTests {
    func element(_ genre: String, _ origine: String) throws -> ElementCorbeille {
        ElementCorbeille(kind: genre, id: 4, name: "Plan", origin: origine, deleted_by: "toi", via: "le site",
                         deleted_at: try #require(Horodatage("2026-12-22T23:30:00+01:00")), contents: nil)
    }

    func espace(_ nom: String, aMoi: Bool) -> Espace {
        Espace(slug: UUID().uuidString, name: nom, color: "teal", icon: "home", archived: false, mine: aMoi, auto_mp4: false, auto_heic_jpeg: false)
    }

    @Test func laDateSuitLeReglageDeSesEspaces() throws {
        let espaces = [espace("École", aMoi: true), espace("Projet", aMoi: false), espace("Cours", aMoi: true), espace("Cours", aMoi: false)]
        #expect(try element("note", "École").disparition(jours: 30, espaces: espaces) == Jour("2027-01-21"))
        #expect(try element("note", "Projet").disparition(jours: 30, espaces: espaces) == nil, "le réglage est celui du propriétaire")
        #expect(try element("note", "Cours").disparition(jours: 30, espaces: espaces) == nil, "deux espaces du même nom")
        #expect(try element("note", "Parti").disparition(jours: 30, espaces: espaces) == nil)
    }

    @Test func unEspaceNeSeRestaurePasDansLApp() throws {
        let espace = try element("espace", "École")
        let dossier = try element("dossier", "École")
        #expect(!espace.restaurable)
        #expect(dossier.restaurable)
        #expect(espace.cle != dossier.cle)
    }

    @Test func ceQuiEstSupprimeEntreDansLaCorbeilleEtEnSort() async throws {
        let app = ClientAPI(base: URL(string: "https://essai.test")!, transport: TransportEssai(), coffre: CoffreMemoire(renouvellement: "essai"),
                            cache: Cache(dossier: dossierTemporaire()))
        func corbeille() async -> [String] {
            let flux: AsyncThrowingStream<Lu<[ElementCorbeille]>, Error> = app.lire("/trash", [:])
            return await lireTout(flux).valeurs.last?.valeur.map(\.cle).sorted() ?? ["erreur"]
        }
        let avant = await corbeille()
        #expect(avant.isEmpty)
        try await app.supprimer("/files/3")
        try await app.supprimer("/folders/2")
        try await app.supprimer("/notes/1")
        let pleine = await corbeille()
        #expect(pleine == ["dossier-2", "fichier-3", "note-1"])
        let _: Vide = try await app.ecrire(.post, "/trash/fichier/3/restore", Vide())
        let _: Vide = try await app.ecrire(.post, "/trash/note/1/restore", Vide())
        let reste = await corbeille()
        #expect(reste == ["dossier-2"])
    }
}
