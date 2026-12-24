import Foundation
import Testing
@testable import SurvolKit

func tache(_ id: Int, _ titre: String, jour: String?, heure: String? = nil, statut: StatutTache = .todo) -> Tache {
    Tache(id: id, title: titre, done: statut == .done, status: statut, due_date: jour.flatMap { Jour($0) },
          due_time: heure.flatMap { Heure($0) }, priority: .normal, note: "secret", items: [], repeat: nil, space: "ecole", done_at: nil)
}

@Suite struct RappelsTests {
    let clair = ReglagesRappels(cours: 10, taches: true, discret: false)
    func instant(_ s: String) -> Date { Horodatage(s)!.date }

    func programme(_ evenements: [Evenement] = [], _ taches: [Tache] = [], _ reglages: ReglagesRappels? = nil,
                   a maintenant: String = "2027-01-01T00:00:00+01:00") -> [Rappel] {
        Rappels.programme(evenements: evenements, taches: taches, reglages: reglages ?? clair, maintenant: instant(maintenant))
    }

    @Test func rienTantQueRienNEstChoisi() {
        let cours = evenement("Maths", "2027-01-11T10:15:00+01:00", "2027-01-11T12:00:00+01:00")
        #expect(programme([cours], [tache(1, "Rendre", jour: "2027-01-11")], ReglagesRappels()).isEmpty)
        #expect(!ReglagesRappels().actif)
        #expect(ReglagesRappels().discret, "le contenu est masqué par défaut")
    }

    @Test func dixMinutesAvantUnCours() {
        let cours = evenement("Maths", "2027-01-11T10:15:00+01:00", "2027-01-11T12:00:00+01:00", lieu: "B204")
        let rappels = programme([cours])
        #expect(rappels.map(\.date) == [instant("2027-01-11T10:05:00+01:00")])
        #expect(rappels.first?.titre == "Maths")
        #expect(rappels.first?.texte == "Dans 10 min · B204")
        #expect(programme([cours], a: "2027-01-11T10:05:00+01:00").isEmpty, "trop tard")
    }

    @Test func unCoursDeplaceOuAnnuleRemplaceLeProgramme() {
        let avant = evenement("Maths", "2027-01-11T10:15:00+01:00", "2027-01-11T12:00:00+01:00")
        let apres = evenement("Maths", "2027-01-12T08:00:00+01:00", "2027-01-12T10:00:00+01:00")
        #expect(programme([avant]).map(\.date) != programme([apres]).map(\.date))
        #expect(programme([apres]).map(\.date) == [instant("2027-01-12T07:50:00+01:00")])
        #expect(programme([]).isEmpty)
    }

    @Test func uneJourneeEntiereNeSonnePas() {
        #expect(programme([evenement("Férié", "2027-01-11T00:00:00+01:00", "2027-01-12T00:00:00+01:00", journee: true)]).isEmpty)
        #expect(programme([evenement("Congés", "2027-01-11T00:00:00+01:00", "2027-01-11T23:59:00+01:00")]).isEmpty)
    }

    /// L'heure change le dimanche 28 mars 2027 : 17:00 reste 17:00 à Paris.
    @Test func leChangementDHeureNeDecalePas() {
        let rappels = programme([
            evenement("Lundi", "2027-03-29T08:00:00+02:00", "2027-03-29T09:00:00+02:00"),
        ], [tache(1, "Samedi", jour: "2027-03-27", heure: "17:00"), tache(2, "Dimanche", jour: "2027-03-28", heure: "17:00"),
            tache(3, "Octobre", jour: "2027-10-31")], a: "2027-03-26T00:00:00+01:00")
        #expect(rappels.map(\.date) == [
            instant("2027-03-27T16:00:00Z"), instant("2027-03-28T15:00:00Z"),
            instant("2027-03-29T05:50:00Z"), instant("2027-10-31T08:00:00Z"),
        ])
    }

    @Test func lesTachesSansHeureDUnJourNeFontQuUnRappel() {
        let rappels = programme([], [
            tache(2, "Lire", jour: "2027-01-11"), tache(1, "Rendre", jour: "2027-01-11"),
            tache(3, "Finie", jour: "2027-01-11", statut: .done), tache(4, "Un jour", jour: nil),
        ])
        #expect(rappels.count == 1)
        #expect(rappels.first?.date == instant("2027-01-11T09:00:00+01:00"))
        #expect(rappels.first?.titre == "2 tâches à faire aujourd’hui")
        #expect(rappels.first?.texte == "Rendre, Lire")
    }

    @Test func discretNeDitNiMatiereNiLieuNiTitre() {
        let rappels = programme(
            [evenement("Maths", "2027-01-11T10:15:00+01:00", "2027-01-11T12:00:00+01:00", lieu: "B204")],
            [tache(1, "Rendre", jour: "2027-01-11", heure: "17:00"), tache(2, "Lire", jour: "2027-01-12")],
            ReglagesRappels(cours: 60, taches: true, discret: true)
        )
        #expect(rappels.map(\.titre) == ["Ça commence dans 1 h", "Une tâche arrive à échéance", "1 tâche à faire aujourd’hui"])
        #expect(rappels.allSatisfy { $0.texte.isEmpty })
    }

    @Test func les64PlusProchesSeulement() {
        let taches = (0..<100).map { tache($0, "T\($0)", jour: Jour("2027-01-02")!.ajouter(jours: 99 - $0).description) }
        let rappels = programme([], taches)
        #expect(rappels.count == 64)
        #expect(rappels.first?.date == instant("2027-01-02T09:00:00+01:00"))
        #expect(rappels.map(\.date) == rappels.map(\.date).sorted())
    }
}
