import SurvolKit
import Testing

@testable import Survol

struct AgendaTests {
    private func h(_ texte: String) throws -> Heure { try #require(Heure(texte)) }

    @Test func changerLeDebutGardeLaDuree() throws {
        var creneau = Creneau(debut: try h("09:00"), fin: try h("10:30"))
        creneau.debut = try h("14:00")
        #expect(creneau.fin == (try h("15:30")))
        #expect(creneau.valable)
    }

    @Test func laFinResteDansLaJournee() throws {
        var creneau = Creneau(debut: try h("09:00"), fin: try h("11:00"))
        creneau.debut = try h("23:00")
        #expect(creneau.fin == (try h("23:59")))
    }

    @Test func creneauPropose() throws {
        let maintenant = try #require(Horodatage("2027-01-11T09:41:00+01:00"))
        #expect(Creneau.propose(pour: maintenant.jour, maintenant: maintenant).debut == (try h("10:00")))
        #expect(Creneau.propose(pour: maintenant.jour.ajouter(jours: 1), maintenant: maintenant).debut == (try h("09:00")))
        let tard = try #require(Horodatage("2027-01-11T23:30:00+01:00"))
        #expect(Creneau.propose(pour: tard.jour, maintenant: tard).debut == (try h("22:00")))
    }

    @Test func moisSuivantEtPrecedent() throws {
        let janvier = try #require(Jour("2027-01-31"))
        #expect(janvier.premierDuMois == Jour("2027-01-01"))
        #expect(janvier.decale(mois: 1) == Jour("2027-02-01"))
        #expect(janvier.decale(mois: -1) == Jour("2026-12-01"))
        #expect(janvier.decale(mois: 12) == Jour("2028-01-01"))
    }
}
