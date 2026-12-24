import Foundation
import Testing
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import SurvolKit

@Suite struct CandidaturesTests {
    /// Le jour de référence des fichiers d'essai.
    let maintenant = Horodatage("2027-01-13T09:41:00+01:00")!.date

    func api() -> ClientAPI {
        let date = maintenant
        return ClientAPI(base: URL(string: "https://essai.test")!, transport: TransportEssai(maintenant: { date }),
                         coffre: CoffreMemoire(renouvellement: "essai"), cache: Cache(dossier: dossierTemporaire()), maintenant: { date })
    }

    func liste(_ a: ClientAPI) async throws -> [Candidature] {
        var derniere: [Candidature] = []
        for try await lu in a.lire("/candidatures", [:]) as AsyncThrowingStream<Lu<[Candidature]>, Error> { derniere = lu.valeur }
        return derniere
    }

    func candidature(_ id: Int, _ etape: EtapeCandidature, envoi: String? = nil, entretien: String? = nil, a heure: String? = nil,
                     reponse: String? = nil, lien: String = "", email: String = "") -> Candidature {
        Candidature(id: id, organization: "O\(id)", position: "", link: lien, stage: etape, sent_on: envoi.flatMap(Jour.init),
                    interview_on: entretien.flatMap(Jour.init), interview_at: heure.flatMap(Heure.init), answered_on: reponse.flatMap(Jour.init),
                    contact_name: "", contact_email: email, note: "", needs_follow_up: false)
    }

    @Test func uneEtapeInconnueNeCassePasLaListe() throws {
        let json = #"{"id":1,"organization":"Acme","position":"","link":"","stage":"signed","sent_on":null,"interview_on":null,"interview_at":null,"answered_on":null,"follow_up_on":null,"contact_name":"","contact_email":"","note":"","needs_follow_up":false,"days_without_answer":null,"champ_futur":1}"#
        #expect(try JSONDecoder().decode(Candidature.self, from: Data(json.utf8)).stage == .to_send)
    }

    /// Comme `candidatures::completer` : l'écran montre tout de suite ce que le serveur rendra.
    @Test func uneEtapeAvanceeASaDate() {
        let jour = Jour("2027-01-13")!, avant = Jour("2027-01-08")!
        let envoyee = candidature(1, .to_send).deplacee(vers: .sent, le: jour)
        #expect(envoyee.stage == .sent)
        #expect(envoyee.sent_on == jour)
        #expect(envoyee.answered_on == nil)
        let repondue = candidature(2, .sent, envoi: "2027-01-08").deplacee(vers: .answered, le: jour)
        #expect(repondue.sent_on == avant, "une date déjà là ne change pas")
        #expect(repondue.answered_on == jour)
        #expect(candidature(3, .sent).deplacee(vers: .to_send, le: jour).sent_on == nil)
        var aRelancer = candidature(4, .sent, envoi: "2027-01-01")
        aRelancer.needs_follow_up = true
        aRelancer.days_without_answer = 12
        #expect(!aRelancer.deplacee(vers: .interview, le: jour).needs_follow_up)
        #expect(aRelancer.deplacee(vers: .interview, le: jour).days_without_answer == nil)
    }

    @Test func chaqueEtapeASonOrdre() {
        let toutes = [
            candidature(1, .sent), candidature(2, .sent, envoi: "2027-01-08"), candidature(3, .sent, envoi: "2027-01-01"),
            candidature(4, .interview, entretien: "2027-01-20", a: "14:00"), candidature(5, .interview, entretien: "2027-01-20", a: "09:00"),
            candidature(6, .interview), candidature(7, .answered, reponse: "2027-01-02"), candidature(8, .answered, reponse: "2027-01-06"),
            candidature(9, .answered), candidature(11, .to_send), candidature(10, .to_send),
        ]
        #expect(toutes.etape(.sent).map(\.id) == [3, 2, 1])
        #expect(toutes.etape(.interview).map(\.id) == [5, 4, 6])
        #expect(toutes.etape(.answered).map(\.id) == [8, 7, 9])
        #expect(toutes.etape(.to_send).map(\.id) == [11, 10], "l'ordre de l'API")
        #expect(toutes.aRelancer.isEmpty)
    }

    @Test func leFormulaireNEnvoieQueCeQuiChange() throws {
        let avant = SaisieCandidature(candidature(1, .interview, envoi: "2027-01-02", entretien: "2027-01-20", a: "14:00"))
        var saisie = avant
        #expect(saisie.corps(depuis: avant) == CorpsCandidature())
        saisie.position = "  Alternance "
        saisie.interview_on = nil
        #expect(saisie.interview_at == nil, "plus de jour, plus d'heure")
        var attendu = CorpsCandidature()
        attendu.position = "Alternance"
        attendu.interview_on = ""
        attendu.interview_at = ""
        #expect(saisie.corps(depuis: avant) == attendu)
        #expect(!SaisieCandidature().valable)
        let objet = try JSONSerialization.jsonObject(with: JSONEncoder().encode(attendu)) as? [String: String]
        #expect(objet == ["position": "Alternance", "interview_on": "", "interview_at": ""], "un champ absent n'est pas envoyé")
    }

    @Test func seulesLesAdressesSuresSOuvrent() {
        #expect(candidature(1, .sent, lien: "https://exemple.test/a").offre != nil)
        #expect(candidature(1, .sent, lien: "javascript:alert(1)").offre == nil)
        #expect(candidature(1, .sent).offre == nil)
        #expect(candidature(1, .sent, email: "rh@exemple.test").courrier?.absoluteString == "mailto:rh@exemple.test")
        #expect(candidature(1, .sent, email: "rh@exemple.test?bcc=x@y.z").courrier?.absoluteString.contains("?") == false)
        #expect(candidature(1, .sent).courrier == nil)
    }

    @Test func lEssaiCreeModifieEtSupprime() async throws {
        let a = api()
        #expect(try await liste(a).aRelancer.map(\.organization) == ["Orange Cyberdéfense"])

        var saisie = SaisieCandidature()
        saisie.organization = "Acme"
        let creee: Candidature = try await a.ecrire(.post, "/candidatures", saisie.corps(depuis: SaisieCandidature()))
        #expect(creee.stage == .to_send && creee.sent_on == nil)

        let envoyee: Candidature = try await a.ecrire(.patch, "/candidatures/\(creee.id)", CorpsCandidature(stage: .sent))
        #expect(envoyee.sent_on == Jour("2027-01-13"), "une étape avancée prend la date du jour")
        let rendue: Candidature = try await a.ecrire(.patch, "/candidatures/\(creee.id)", CorpsCandidature(stage: .to_send, sent_on: ""))
        #expect(rendue.sent_on == nil)

        await #expect(throws: ErreurSurvol.self) {
            let _: Candidature = try await a.ecrire(.post, "/candidatures", CorpsCandidature())
        }
        try await a.supprimer("/candidatures/\(creee.id)")
        #expect(try await liste(a).contains { $0.id == creee.id } == false)
    }
}
