import Foundation
import Testing
@testable import SurvolKit

@Suite struct SignalementsTests {
    func api() -> ClientAPI {
        ClientAPI(base: URL(string: "https://essai.test")!, transport: TransportEssai(), coffre: CoffreMemoire(renouvellement: "essai"),
                  cache: Cache(dossier: dossierTemporaire()))
    }

    func json(_ formulaire: FormulaireSignalement) throws -> [String: Any] {
        try #require(try JSONSerialization.jsonObject(with: JSONEncoder().encode(formulaire.corps)) as? [String: Any])
    }

    let accord = AccordEcole(title: "T", paragraphs: ["a", "b"], agree: "D'accord")

    @Test func lAccordNePartJamaisAuPremierEssai() throws {
        var formulaire = FormulaireSignalement(CibleSignalement(.message, 5))
        #expect(!formulaire.pret, "il manque le motif")
        formulaire.motif = "haine"
        formulaire.accord = true
        #expect(formulaire.pret)
        let corps = try json(formulaire)
        #expect(corps["school_reads"] == nil)
        #expect(corps["type"] as? String == "message")
        #expect(corps["id"] as? Int == 5)
    }

    @Test func lAccordSeCocheApresAvoirLu() throws {
        var formulaire = FormulaireSignalement(CibleSignalement(.person, 4))
        formulaire.motif = "haine"
        formulaire.accord = true
        formulaire.recevoir(RefusSignalement(error: "e", school_reads: accord))
        #expect(!formulaire.accord, "jamais cochée d'avance")
        #expect(!formulaire.pret)
        #expect(try json(formulaire)["school_reads"] == nil)
        formulaire.accord = true
        #expect(formulaire.pret)
        #expect(try json(formulaire)["school_reads"] as? Bool == true)
        #expect(FormulaireSignalement(formulaire.cible).refus == nil, "rien n'est gardé pour la fois suivante")
    }

    @Test func unRefusSimpleNeDemandePasDAccord() {
        var formulaire = FormulaireSignalement(CibleSignalement(.person, 2))
        formulaire.motif = "haine"
        formulaire.recevoir(RefusSignalement(error: "10 signalements", school_reads: nil))
        #expect(formulaire.pret)
        formulaire.recevoir(RefusSignalement(error: "e", school_reads: accord))
        formulaire.recevoir(RefusSignalement(error: "trop long", school_reads: nil))
        #expect(formulaire.refus?.school_reads == accord, "c'est toujours l'école qui lira")
        #expect(formulaire.refus?.error == "trop long")
    }

    @Test func leServeurDEssaiDemandeLAccordPuisAccepte() async throws {
        let app = api()
        var formulaire = FormulaireSignalement(CibleSignalement(.person, 4))
        formulaire.motif = "harcelement"
        do {
            try await app.signaler(formulaire)
            Issue.record("l'accord aurait dû être demandé")
        } catch let refus as RefusSignalement {
            #expect(refus.school_reads?.paragraphs.count == 2)
            formulaire.recevoir(refus)
        }
        formulaire.accord = true
        try await app.signaler(formulaire)
        let suivis = await lireTout(app.lire("/reports", [:]) as AsyncThrowingStream<Lu<[SuiviSignalement]>, Error>)
        #expect(suivis.valeurs.last?.valeur.count == 1)
    }

    @Test func bloquerFermeLaConversationEtDebloquerLaRouvre() async throws {
        let app = api()
        func etat() async -> String? {
            await lireTout(app.lire("/messaging/conversations/1", [:]) as AsyncThrowingStream<Lu<Conversation>, Error>).valeurs.last?.valeur.state
        }
        let _: Vide = try await app.ecrire(.put, "/blocks/2", Vide())
        let bloquee = await etat()
        #expect(bloquee == "blocked")
        try await app.supprimer("/blocks/2")
        let ouverte = await etat()
        #expect(ouverte == "open")
    }
}
