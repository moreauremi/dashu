import Foundation
import Testing
@testable import SurvolKit

@Suite struct DateTapeeTests {
    /// Mardi 22 décembre 2026, 10 h : la fin de l'année est tout près.
    func lire(_ phrase: String, le jour: String = "2026-12-22", a heure: String = "10:00") -> DateTapee? {
        DateTapee(phrase, aujourdhui: Jour(jour)!, maintenant: Heure(heure)!)
    }

    /// « titre | jour | heure », pour lire les cas d'un coup d'œil.
    func resume(_ phrase: String, le jour: String = "2026-12-22", a heure: String = "10:00") -> String? {
        lire(phrase, le: jour, a: heure).map { "\($0.titre) | \($0.jour) | \($0.heure?.description ?? "-")" }
    }

    @Test(arguments: [
        ("Rendre le TP demain 14h", "Rendre le TP | 2026-12-23 | 14:00"),
        ("Rendre le TP demain à 14h30", "Rendre le TP | 2026-12-23 | 14:30"),
        ("Rendre le TP pour demain", "Rendre le TP | 2026-12-23 | -"),
        ("rendre le tp AUJOURD’HUI", "rendre le tp | 2026-12-22 | -"),
        ("Appeler Léa après-demain", "Appeler Léa | 2026-12-24 | -"),
        ("Appeler Léa apres demain", "Appeler Léa | 2026-12-24 | -"),
        ("Demain, acheter du pain", "acheter du pain | 2026-12-23 | -"),
    ])
    func lesMotsDuJour(_ phrase: String, _ attendu: String) {
        #expect(resume(phrase) == attendu)
    }

    /// Comme la barre de commandes du site : le prochain, jamais aujourd'hui.
    @Test func lesJoursDeLaSemaine() {
        #expect(resume("Réviser lundi") == "Réviser | 2026-12-28 | -")
        #expect(resume("Réviser mardi") == "Réviser | 2026-12-29 | -", "aujourd'hui est un mardi : celui d'après")
        #expect(resume("Réviser vendredi prochain 9h") == "Réviser | 2026-12-25 | 09:00")
        #expect(resume("Réviser avant le samedi") == "Réviser | 2026-12-26 | -")
        #expect(resume("Réviser jeudi", le: "2026-12-31") == "Réviser | 2027-01-07 | -", "l'année passe")
        #expect(resume("Préparer lundi pour mercredi") == "Préparer lundi | 2026-12-23 | -", "le dernier dit gagne")
    }

    @Test func lesQuantiemes() {
        #expect(resume("Payer le loyer le 5") == "Payer le loyer | 2027-01-05 | -", "le 5 décembre est passé")
        #expect(resume("Payer le loyer le 28") == "Payer le loyer | 2026-12-28 | -")
        #expect(resume("Payer le loyer le 22") == "Payer le loyer | 2026-12-22 | -")
        #expect(resume("Rendre le dossier le 5 à 14h") == "Rendre le dossier | 2027-01-05 | 14:00")
        #expect(resume("Bilan le 31", le: "2027-02-10") == "Bilan | 2027-03-31 | -", "février n'a pas de 31")
        #expect(resume("Réunion mardi 5") == "Réunion | 2027-01-05 | -")
        #expect(resume("Réunion lundi 5") == nil, "le 5 est un mardi : rien de sûr")
    }

    @Test func lesDatesEntieres() {
        #expect(resume("Oral le 12 janvier") == "Oral | 2027-01-12 | -", "janvier est l'an prochain")
        #expect(resume("Oral 30 décembre 8h") == "Oral | 2026-12-30 | 08:00")
        #expect(resume("Oral le 1er mars") == "Oral | 2027-03-01 | -")
        #expect(resume("Oral le 3 février 2028") == "Oral | 2028-02-03 | -")
        #expect(resume("Oral le 14/11") == "Oral | 2027-11-14 | -")
        #expect(resume("Oral 14/11/26") == "Oral | 2026-11-14 | -", "l'année est écrite : elle est crue")
        #expect(resume("Oral 2027-02-03") == "Oral | 2027-02-03 | -")
        #expect(resume("Oral le 30 février") == nil)
    }

    @Test func lesHeures() {
        #expect(resume("Appeler le garage 14h30") == "Appeler le garage | 2026-12-22 | 14:30", "encore à venir : aujourd'hui")
        #expect(resume("Appeler le garage 9h") == "Appeler le garage | 2026-12-23 | 09:00", "déjà passée : demain")
        #expect(resume("Appeler le garage 14:30") == "Appeler le garage | 2026-12-22 | 14:30")
        #expect(resume("Appeler le garage demain 14 h 30") == "Appeler le garage | 2026-12-23 | 14:30")
        #expect(resume("Appeler le garage à 14 h") == "Appeler le garage | 2026-12-22 | 14:00")
        #expect(resume("Déjeuner demain à midi") == "Déjeuner | 2026-12-23 | 12:00")
        #expect(resume("Prendre le train à 6h12 demain") == "Prendre le train | 2026-12-23 | 06:12")
    }

    /// Rien d'inventé : l'heure n'est pas dite, le titre garde les mots.
    @Test func demainMatin() {
        #expect(resume("Appeler Léa demain matin") == "Appeler Léa demain matin | 2026-12-23 | -")
    }

    @Test(arguments: [
        "Réviser 2h", "Réviser pendant 10h", "Exercice 1/2", "Lire le 5 contre 5", "Cours du mar et sam", "Ranger la mer",
        "Film en 16:9", "TP 25h", "Revoir lundi dernier", "Sport chaque lundi", "Acheter du pain", "demain 14h", "",
    ])
    func rienAProposer(_ phrase: String) {
        #expect(lire(phrase) == nil)
    }
}
