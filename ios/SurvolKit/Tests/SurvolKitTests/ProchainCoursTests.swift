import Foundation
import Testing
@testable import SurvolKit

/// Un événement à l'heure de Paris, pour les tests du système (rappels, widget, Siri).
func evenement(_ titre: String, _ debut: String, _ fin: String, lieu: String = "", journee: Bool = false,
               espace: String = "ecole", perso: Int? = nil) -> Evenement {
    Evenement(title: titre, subject: titre, details: "Prof", location: lieu, start: Horodatage(debut)!, end: Horodatage(fin)!,
              all_day: journee, space: espace, event: perso)
}

@Suite struct ProchainCoursTests {
    let maths = evenement("Maths", "2027-01-11T10:15:00+01:00", "2027-01-11T12:00:00+01:00", lieu: "B204")

    func phrase(_ instant: String, _ evenements: [Evenement]? = nil) -> String {
        Agenda.phrase(parmi: evenements ?? [maths], maintenant: Horodatage(instant)!.date)
    }

    @Test func phraseSelonLeMoment() {
        #expect(phrase("2027-01-11T08:00:00+01:00") == "Maths, aujourd’hui à 10 h 15 (B204).")
        #expect(phrase("2027-01-10T23:59:00+01:00") == "Maths, demain à 10 h 15 (B204).")
        #expect(phrase("2027-01-07T08:00:00+01:00") == "Maths, lundi à 10 h 15 (B204).")
        #expect(phrase("2027-01-04T08:00:00+01:00") == "Maths, lundi 11/01 à 10 h 15 (B204).")
        #expect(phrase("2027-01-11T10:15:00+01:00") == "Maths, jusqu’à 12 h. Rien d’autre de prévu cette semaine.")
        #expect(phrase("2027-01-11T12:00:00+01:00") == "Rien à heure fixe dans les deux prochaines semaines.")
    }

    @Test func pendantUnEvenementSiriDitAussiLaSuite() {
        let pendant = "2027-01-11T11:00:00+01:00"
        let club = evenement("Club", "2027-01-11T17:30:00+01:00", "2027-01-11T19:00:00+01:00", lieu: "")
        let anglais = evenement("Anglais", "2027-01-12T09:00:00+01:00", "2027-01-12T10:00:00+01:00", lieu: "A102")
        let loin = evenement("Examen", "2027-01-18T09:00:00+01:00", "2027-01-18T10:00:00+01:00", lieu: "")
        #expect(phrase(pendant, [anglais, club, maths]) == "Maths, jusqu’à 12 h. Ensuite : Club, aujourd’hui à 17 h 30.")
        #expect(phrase(pendant, [maths, anglais]) == "Maths, jusqu’à 12 h. Ensuite : Anglais, demain à 9 h (A102).")
        #expect(phrase(pendant, [maths, loin]) == "Maths, jusqu’à 12 h. Rien d’autre de prévu cette semaine.", "dans sept jours")
    }

    @Test func lesGrillesCouvrentDeuxSemaines() {
        for n in 0..<800 {
            let jour = Jour("2026-12-22")!.ajouter(jours: n)
            let grilles = Agenda.grilles(depuis: jour)
            #expect(grilles[0].debut <= jour)
            #expect(grilles[grilles.count - 1].fin >= jour.ajouter(jours: 14))
            if grilles.count == 2 { #expect(grilles[1].debut <= grilles[0].fin.ajouter(jours: 1), "pas de trou") }
        }
    }
}
