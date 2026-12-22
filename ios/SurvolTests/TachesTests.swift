import SurvolKit
import Testing

@testable import Survol

struct TachesTests {
    @Test(arguments: ["daily", "weekdays", "weekly:1,3,5", "monthly:31"])
    func uneRegleFaitLAllerRetour(_ regle: String) {
        #expect(Repetition(regle: regle).regle == regle)
    }

    @Test func uneRegleInconnueNeSeRepetePas() {
        #expect(Repetition(regle: nil) == .jamais)
        #expect(Repetition(regle: "yearly:3") == .jamais)
        #expect(Repetition(regle: "weekly:9") == .jamais)
    }

    @Test func textes() {
        #expect(Repetition(regle: "weekly:4").texte == "chaque jeudi")
        #expect(Repetition(regle: "weekly:4,1").texte == "lun., jeu.")
        #expect(Repetition(regle: "monthly:1").texte == "le 1er du mois")
    }

    @Test func seulesNosTachesSeDeposent() {
        #expect(TacheGlissee.id(TacheGlissee.texte(12)) == 12)
        #expect(TacheGlissee.id("12") == nil)
        #expect(TacheGlissee.id("survol-tache:abc") == nil)
    }

    @Test func joursRelatifs() throws {
        let lundi = try #require(Jour("2027-01-11"))
        #expect(lundi.ajouter(jours: -1).relatif(a: lundi) == "hier")
        #expect(lundi.relatif(a: lundi) == "aujourd’hui")
        #expect(lundi.ajouter(jours: 3).relatif(a: lundi) == "jeu. 14 janv.")
        #expect(lundi.ajouter(jours: -11).relatif(a: lundi) == "jeu. 31 déc. 2026")
    }
}
