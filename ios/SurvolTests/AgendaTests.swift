import Foundation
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

    @Test func uneHeureDepuisLEndroitTouche() throws {
        #expect(Creneau.dUneHeure(depuis: try h("14:30")).fin == (try h("15:30")))
        #expect(Creneau.dUneHeure(depuis: try h("23:00")).fin == (try h("23:59")))
        #expect(Creneau.dUneHeure(depuis: try h("23:00")).valable)
    }

    @Test func creneauPropose() throws {
        let maintenant = try #require(Horodatage("2027-01-11T09:41:00+01:00"))
        #expect(Creneau.propose(pour: maintenant.jour, maintenant: maintenant).debut == (try h("10:00")))
        #expect(Creneau.propose(pour: maintenant.jour.ajouter(jours: 1), maintenant: maintenant).debut == (try h("09:00")))
        let tard = try #require(Horodatage("2027-01-11T23:30:00+01:00"))
        #expect(Creneau.propose(pour: tard.jour, maintenant: tard).debut == (try h("22:00")))
    }

    /// Créé, déplacé puis supprimé : l'écran suit chaque réponse, sans attendre la relecture du mois.
    @Test @MainActor func unEvenementSeDeplaceSansChangerDIdentite() async throws {
        let session = Session(
            serveur: URL(string: "https://essai.invalid")!,
            transport: TransportEssai(),
            coffre: CoffreMemoire(renouvellement: "essai"),
            cache: Cache(dossier: URL.temporaryDirectory.appending(path: "agenda-\(UUID().uuidString)"))
        )
        let espaces = EspaceActif(session: session)
        await espaces.charger()
        let modele = ModeleAgenda(session: session, espaces: espaces)
        let jour = modele.jour
        await modele.charger(modele.mois)
        func trouve() -> Evenement? { modele.journee(jour).horaires.map(\.evenement).first { $0.title == "Oral blanc" } }

        let corps = CorpsEvenement(title: "Oral blanc", date: jour, start: Heure("10:00"), end: Heure("11:00"), space: "perso")
        #expect(await modele.enregistrer(corps, id: nil) == nil)
        let cree = try #require(trouve())
        #expect(modele.enregistres == 1)

        #expect(await modele.enregistrer(CorpsEvenement(start: Heure("14:00"), end: Heure("15:00")), id: cree.event) == nil)
        let deplace = try #require(trouve())
        #expect(deplace.start.heure == Heure("14:00"))
        #expect(deplace.id == cree.id, "le bloc glisse, il n'est pas remplacé")

        modele.supprimer(try #require(cree.event))
        #expect(trouve() == nil, "il part tout de suite")
    }

    @Test func moisSuivantEtPrecedent() throws {
        let janvier = try #require(Jour("2027-01-31"))
        #expect(janvier.premierDuMois == Jour("2027-01-01"))
        #expect(janvier.decale(mois: 1) == Jour("2027-02-01"))
        #expect(janvier.decale(mois: -1) == Jour("2026-12-01"))
        #expect(janvier.decale(mois: 12) == Jour("2028-01-01"))
    }
}
