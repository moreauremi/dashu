import Foundation
import Testing
@testable import SurvolKit

@Suite struct TempsTests {
    func j(_ s: String) -> Jour { Jour(s)! }
    func h(_ s: String) -> Horodatage { Horodatage(s)! }

    @Test func jourLitEtRefuse() {
        #expect(Jour("2026-12-22")?.description == "2026-12-22")
        #expect(Jour("2026-02-29") == nil, "2026 n'est pas bissextile")
        #expect(Jour("2028-02-29") != nil)
        #expect(Jour("2026-13-01") == nil)
        #expect(Jour("26-12-22") == nil)
        #expect(Jour("2026-12-+1") == nil, "pas de signe dans un jour")
        #expect(Heure("25:00") == nil)
        #expect(Heure("08:5") == nil)
        #expect(Heure("08:05")?.minutes == 485)
    }

    @Test func jourDeSemaineEtCalendrier() {
        #expect(j("2026-12-22").jourDeSemaine == 2, "mardi")
        #expect(j("2027-01-13").jourDeSemaine == 3, "mercredi")
        #expect(j("1970-01-01").numero == 0)
        #expect(Jour(numero: 20_000) == j("2024-10-04"))
        #expect(j("2026-12-22").ajouter(jours: 10) == j("2027-01-01"))
        #expect(j("2026-03-01").ajouter(jours: -1) == j("2026-02-28"))
        #expect(j("2026-12-22").lundi == j("2026-12-21"))
        #expect(j("2026-12-22").jours(jusqua: j("2027-01-13")) == 22)
    }

    @Test func numeroDeSemaineISO() {
        #expect(j("2027-01-13").semaine == 2, "le sous-titre de l'Agenda de la maquette : semaine 2")
        #expect(j("2026-12-31").semaine == 53)
        #expect(j("2027-01-01").semaine == 53, "jeudi 31 déc. 2026 ouvre la semaine 53 : le 1er janvier 2027 y reste")
        #expect(j("2027-01-04").semaine == 1)
        #expect(j("2024-12-30").semaine == 1, "lundi 30 déc. 2024 est dans la semaine 1 de 2025")
        #expect(j("2021-01-03").semaine == 53)
    }

    @Test func horodatageLitLeTexteDuServeur() {
        let x = h("2026-12-22T08:30:00+01:00")
        #expect(x.jour == j("2026-12-22"))
        #expect(x.heure == Heure("08:30"))
        #expect(x.instant == 1_797_924_600)
        #expect(x.description == "2026-12-22T08:30:00+01:00")
        #expect(h("2026-07-14T23:30:00+02:00").jour == j("2026-07-14"), "le jour est celui du texte, pas celui de l'UTC")
        #expect(h("2026-12-22T08:30:00Z").instant == x.instant + 3600)
        #expect(h("2026-12-22T08:30:00.123+01:00") == x, "fractions ignorées")
        #expect(h("2026-12-22T08:30:00-05:00").decalage == -18_000)
        #expect(Horodatage("2026-12-22 08:30:00+01:00") == nil)
        #expect(Horodatage("2026-12-22T08:30:00") == nil, "sans décalage : refusé")
        #expect(Horodatage("2026-12-22T24:00:00+01:00") == nil)
        #expect(h("2026-12-22T08:30:00+01:00") < h("2026-12-22T08:31:00+01:00"))
    }

    @Test func horodatageSeCodeEtSeDecode() throws {
        struct E: Codable { let t: Horodatage }
        let e = try JSONDecoder().decode(E.self, from: Data(#"{"t":"2026-03-29T03:30:00+02:00"}"#.utf8))
        #expect(e.t.instant == h("2026-03-29T01:30:00Z").instant)
        #expect(String(decoding: try JSONEncoder().encode(e), as: UTF8.self) == #"{"t":"2026-03-29T03:30:00+02:00"}"#)
        #expect(throws: DecodingError.self) { try JSONDecoder().decode(E.self, from: Data(#"{"t":"hier"}"#.utf8)) }
    }

    // MARK: Paris et changements d'heure

    @Test func lesJoursDeChangementDHeureNOntPas24Heures() {
        #expect(Paris.duree(j("2026-03-29")) == 23 * 3600)
        #expect(Paris.duree(j("2026-10-25")) == 25 * 3600)
        #expect(Paris.duree(j("2026-12-22")) == 24 * 3600)
        #expect(Paris.duree(j("2027-03-28")) == 23 * 3600)
        #expect(Paris.duree(j("2027-10-31")) == 25 * 3600)
    }

    @Test func decalageParisAuxBascules() {
        let mars = h("2026-03-29T01:00:00Z").instant
        #expect(Paris.decalage(instant: mars - 1) == 3600)
        #expect(Paris.decalage(instant: mars) == 7200)
        let octobre = h("2026-10-25T01:00:00Z").instant
        #expect(Paris.decalage(instant: octobre - 1) == 7200)
        #expect(Paris.decalage(instant: octobre) == 3600)
    }

    @Test func heureInexistanteAvanceHeureDoubleGardeLaPremiere() {
        // 29 mars 2026 : 02:30 n'existe pas, on avance d'une heure (03:30, +02:00 = 01:30 UTC).
        #expect(Paris.instant(j("2026-03-29"), Heure("02:30")!) == h("2026-03-29T01:30:00Z").instant)
        // 25 octobre 2026 : 02:30 existe deux fois, on prend la première (+02:00 = 00:30 UTC).
        #expect(Paris.instant(j("2026-10-25"), Heure("02:30")!) == h("2026-10-25T00:30:00Z").instant)
        #expect(Paris.instant(j("2026-12-22"), Heure("00:00")!) == h("2026-12-22T00:00:00+01:00").instant)
    }

    @Test func horodatageDeDateLitParis() {
        let ete = Horodatage(date: Date(timeIntervalSince1970: TimeInterval(h("2026-07-14T21:30:00Z").instant)))
        #expect(ete.description == "2026-07-14T23:30:00+02:00")
        #expect(ete.jour == j("2026-07-14"))
        let hiver = Horodatage(date: Date(timeIntervalSince1970: TimeInterval(h("2026-12-22T23:30:00Z").instant)))
        #expect(hiver.jour == j("2026-12-23"), "23 h 30 UTC en hiver, il est déjà demain à Paris")
    }

    /// La règle européenne écrite en dur doit donner ce que dit la base des fuseaux du système, de 2020 à 2040.
    @Test func laRegleEuropeenneEgaleLaBaseDesFuseaux() throws {
        guard let paris = TimeZone(identifier: "Europe/Paris") else { return } // pas de base de fuseaux : rien à comparer
        var t = h("2020-01-01T00:00:00Z").instant
        let fin = h("2040-01-01T00:00:00Z").instant
        var ecarts: [Int] = []
        while t < fin {
            if Paris.decalage(instant: t) != paris.secondsFromGMT(for: Date(timeIntervalSince1970: TimeInterval(t))) { ecarts.append(t) }
            t += 1800
        }
        #expect(ecarts.isEmpty, "premiers instants en désaccord : \(ecarts.prefix(3))")
    }
}
