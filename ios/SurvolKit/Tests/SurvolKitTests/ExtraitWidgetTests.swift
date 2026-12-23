import Foundation
import Testing
@testable import SurvolKit

@Suite struct ExtraitWidgetTests {
    func instant(_ s: String) -> Date { Horodatage(s)!.date }

    var extrait: ExtraitWidget {
        ExtraitWidget(
            evenements: [
                evenement("Hier", "2027-01-10T08:00:00+01:00", "2027-01-10T09:00:00+01:00"),
                evenement("Maths", "2027-01-11T10:00:00+01:00", "2027-01-11T12:00:00+01:00", lieu: "B204"),
                evenement("Club", "2027-01-11T18:00:00+01:00", "2027-01-11T19:00:00+01:00", perso: 4),
                evenement("Anglais", "2027-01-12T08:00:00+01:00", "2027-01-12T09:00:00+01:00"),
                evenement("Trop loin", "2027-01-18T08:00:00+01:00", "2027-01-18T09:00:00+01:00"),
                evenement("Encore plus loin", "2027-01-19T08:00:00+01:00", "2027-01-19T09:00:00+01:00"),
            ],
            taches: [
                tache(1, "Retard", jour: "2027-01-09"), tache(2, "Demain", jour: "2027-01-12"), tache(3, "Faite", jour: "2027-01-11", statut: .done),
                tache(4, "Sans jour", jour: nil), tache(5, "Trop loin", jour: "2027-01-18"),
            ],
            couleurs: ["ecole": "blue"], discret: true, debut: Jour("2027-01-11")!
        )
    }

    @Test func neGardeQueLeNecessaire() throws {
        #expect(extrait.evenements.map(\.title) == ["Maths", "Club", "Anglais", "Trop loin"], "après sept jours, le premier seulement")
        #expect(extrait.taches.map(\.id) == [1, 2])
        let texte = String(decoding: try JSONEncoder().encode(extrait), as: UTF8.self)
        #expect(!texte.contains("Prof"))
        #expect(!texte.contains("secret"), "la note d'une tâche ne sort pas de l'app")
    }

    @Test func leWidgetSuitLaJournee() {
        let matin = instant("2027-01-11T08:00:00+01:00"), soir = instant("2027-01-11T12:00:00+01:00")
        #expect(extrait.prochainCours(a: matin)?.evenement.title == "Maths")
        #expect(extrait.prochainCours(a: soir)?.evenement.title == "Club", "un événement à soi compte aussi")
        #expect(extrait.agendaDuJour(a: matin).map(\.title) == ["Maths", "Club"])
        #expect(extrait.agendaDuJour(a: soir).map(\.title) == ["Club"])
        #expect(extrait.tachesDuJour(a: matin).map(\.id) == [1])
        #expect(extrait.tachesDuJour(a: instant("2027-01-12T08:00:00+01:00")).map(\.id) == [1, 2])
    }

    @Test func leGrandWidgetGardeCeQuiEstFini() {
        let journee = ExtraitWidget(
            evenements: [
                evenement("Anglais", "2027-01-11T08:00:00+01:00", "2027-01-11T09:00:00+01:00"),
                evenement("Salon", "2027-01-11T00:00:00+01:00", "2027-01-12T00:00:00+01:00", journee: true),
                evenement("Maths", "2027-01-11T10:00:00+01:00", "2027-01-11T12:00:00+01:00"),
                evenement("Club", "2027-01-11T18:00:00+01:00", "2027-01-11T19:00:00+01:00"),
                evenement("Demain", "2027-01-12T08:00:00+01:00", "2027-01-12T09:00:00+01:00"),
            ],
            taches: [], couleurs: [:], discret: false, debut: Jour("2027-01-11")!
        )
        func montres(_ s: String, _ maximum: Int) -> String {
            let (montres, autres) = journee.journee(a: instant(s), maximum: maximum)
            return montres.map(\.title).joined(separator: ", ") + " +\(autres)"
        }
        #expect(montres("2027-01-11T17:00:00+01:00", 6) == "Salon, Anglais, Maths, Club +0")
        #expect(montres("2027-01-11T17:00:00+01:00", 3) == "Salon, Maths, Club +1", "ce qui est fini part d'abord")
        #expect(montres("2027-01-11T07:00:00+01:00", 3) == "Salon, Anglais, Maths +1", "rien n'est fini : la suite attend")
        #expect(montres("2027-01-11T23:00:00+01:00", 6) == "Salon, Anglais, Maths, Club +0", "le soir, la journée reste")
    }

    @Test func aujourdhuiFiniLeWidgetMontreLaSuite() {
        // Le 15 janvier 2027 est un vendredi.
        var semaine = ExtraitWidget(
            evenements: [
                evenement("Maths", "2027-01-15T10:00:00+01:00", "2027-01-15T12:00:00+01:00"),
                evenement("Salon", "2027-01-18T00:00:00+01:00", "2027-01-19T00:00:00+01:00", journee: true),
                evenement("Anglais", "2027-01-18T08:00:00+01:00", "2027-01-18T09:00:00+01:00"),
            ],
            taches: [], couleurs: [:], discret: false, debut: Jour("2027-01-15")!
        )
        func suite(_ s: String) -> String? {
            semaine.apresAujourdhui(a: instant(s)).map { "\($0.title) \($0.start.jour.quand(depuis: Paris.jour(instant(s))))" }
        }
        #expect(suite("2027-01-15T11:59:00+01:00") == nil, "il reste un cours")
        #expect(suite("2027-01-15T12:00:00+01:00") == "Anglais lundi", "demain est vide, le week-end aussi")
        #expect(suite("2027-01-17T23:59:59+01:00") == "Anglais demain")
        #expect(suite("2027-01-18T00:00:00+01:00") == nil, "minuit passé, c'est aujourd'hui")
        #expect(semaine.instants(depuis: instant("2027-01-15T12:00:00+01:00")).contains(instant("2027-01-18T00:00:00+01:00")), "la frise a son minuit")
        #expect(suite("2027-01-19T00:00:00+01:00") == nil, "rien de connu ensuite")
        semaine.evenements.removeLast()
        #expect(suite("2027-01-15T12:00:00+01:00") == "Salon lundi", "une journée entière compte aussi")
    }

    @Test func pendantLesVacancesLaRentreeSeVoit() {
        let vacances = ExtraitWidget(
            evenements: [
                evenement("Férié", "2027-01-01T00:00:00+01:00", "2027-01-02T00:00:00+01:00", journee: true),
                evenement("Maths", "2027-01-04T08:00:00+01:00", "2027-01-04T09:00:00+01:00"),
                evenement("Anglais", "2027-01-04T09:00:00+01:00", "2027-01-04T10:00:00+01:00"),
            ],
            taches: [], couleurs: [:], discret: false, debut: Jour("2026-12-23")!
        )
        let mercredi = instant("2026-12-23T17:00:00+01:00")
        #expect(vacances.apresAujourdhui(a: mercredi)?.title == "Férié")
        #expect(vacances.prochainCours(a: mercredi)?.evenement.title == "Maths", "« Ensuite » saute la journée entière")
        #expect(vacances.prochainCours(a: mercredi)?.evenement.start.jour.quand(depuis: Paris.jour(mercredi)) == "lundi 04/01")
        #expect(vacances.evenements.count == 2)
        #expect(vacances.perime(a: instant("2026-12-30T00:00:00+01:00")), "l'extrait ne vaut toujours que sept jours")
    }

    @Test func sousLEvenementMontre() {
        func suite(_ s: String) -> [String] {
            switch extrait.suite(a: instant(s)) {
            case .evenement(let e): [e.title]
            case .taches(let taches): taches.map(\.title)
            case .rien: []
            }
        }
        #expect(suite("2027-01-11T08:00:00+01:00") == ["Club"], "Maths est déjà montré")
        #expect(suite("2027-01-11T11:00:00+01:00") == ["Club"], "pendant Maths")
        #expect(suite("2027-01-11T18:30:00+01:00") == ["Retard"], "Anglais est demain : les tâches du jour")
        #expect(suite("2027-01-12T08:30:00+01:00") == ["Retard", "Demain"])
        var sansTache = extrait
        sansTache.taches = []
        #expect(sansTache.suite(a: instant("2027-01-11T18:30:00+01:00")) == .rien)
    }

    @Test func lesInstantsVontJusquaLaFinDeLExtrait() {
        let depart = instant("2027-01-11T11:00:00+01:00")
        let instants = extrait.instants(depuis: depart)
        #expect(instants.first == depart)
        #expect(instants.contains(instant("2027-01-11T12:00:00+01:00")))
        #expect(!instants.contains(instant("2027-01-11T10:00:00+01:00")), "le passé ne sert plus")
        #expect(instants.last == instant("2027-01-18T00:00:00+01:00"))
        #expect(extrait.perime(a: instants.last!))
        #expect(!extrait.perime(a: instant("2027-01-17T23:59:00+01:00")))
        let apres = instant("2027-02-01T00:00:00+01:00")
        #expect(extrait.instants(depuis: apres) == [apres])
    }

    @Test @MainActor func uneCocheDuWidgetNiPerdueNiDoublee() async throws {
        let dossier = dossierTemporaire()
        defer { try? FileManager.default.removeItem(at: dossier) }
        func ouvertes() -> [Int]? { ExtraitWidget.lire(dossier: dossier)?.taches.map(\.id) }
        let envois = Journal()
        try await ExtraitWidget.cocher(1, dossier: dossier) { envois.noter("1") }
        #expect(envois.tout.isEmpty, "déconnecté : rien ne part")

        _ = try extrait.ecrire(dossier: dossier)
        await #expect(throws: ErreurSurvol.horsLigne) {
            try await ExtraitWidget.cocher(1, dossier: dossier) { throw ErreurSurvol.horsLigne }
        }
        #expect(ouvertes() == [1, 2], "sans réseau, elle reste à cocher")
        try await ExtraitWidget.cocher(1, dossier: dossier) { envois.noter("1") }
        #expect(ouvertes() == [2])
        try await ExtraitWidget.cocher(1, dossier: dossier) { envois.noter("1") }
        #expect(envois.tout == ["1"], "touchée deux fois, envoyée une fois")

        try await ExtraitWidget.cocher(2, dossier: dossier) { ExtraitWidget.effacer(dossier: dossier) }
        #expect(ouvertes() == nil, "déconnecté pendant l'envoi : l'extrait ne revient pas")
    }

    @Test func leFichierSEcritUneFoisPuisSEfface() throws {
        let dossier = dossierTemporaire()
        defer { try? FileManager.default.removeItem(at: dossier) }
        #expect(ExtraitWidget.lire(dossier: dossier) == nil)
        #expect(try extrait.ecrire(dossier: dossier))
        #expect(try !extrait.ecrire(dossier: dossier), "rien n'a changé")
        #expect(ExtraitWidget.lire(dossier: dossier) == extrait)
        ExtraitWidget.effacer(dossier: dossier)
        #expect(ExtraitWidget.lire(dossier: dossier) == nil)
    }
}
