import Foundation
import Testing
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import SurvolKit

/// Le serveur vu du compte : le mot de passe coupe tous les jetons et en rend de neufs.
private actor ServeurCompte: Transport {
    private(set) var journal: [String] = []
    private(set) var revoques: [String] = []
    private var acces: Set<String> = ["A0"]
    private var renouvellement = "R0"
    private var numero = 0
    var retenu = false
    var perdre = false
    var moiPerdu = false
    var moi = 1
    var refus: (code: Int, message: String, attente: String?)?

    func regler(retenu: Bool? = nil, perdre: Bool? = nil, moi: Int? = nil, moiPerdu: Bool? = nil) {
        if let moiPerdu { self.moiPerdu = moiPerdu }
        if let retenu { self.retenu = retenu }
        if let perdre { self.perdre = perdre }
        if let moi { self.moi = moi }
    }
    func refuser(_ code: Int, _ message: String, attente: String? = nil) { refus = (code, message, attente) }
    func perimerLesAcces() { acces = [] }
    func attendre(_ ligne: String) async throws {
        while !journal.contains(ligne) { try await Task.sleep(nanoseconds: 1_000_000) }
    }

    private func neufs() -> String {
        numero += 1
        acces.insert("A\(numero)")
        renouvellement = "R\(numero)"
        return #"{"acces":"A\#(numero)","renouvellement":"R\#(numero)","expire_dans":3600}"#
    }

    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        let chemin = (r.url?.path ?? "").replacingOccurrences(of: "/api/app/v1", with: "")
        let jeton = (r.value(forHTTPHeaderField: "Authorization") ?? "").replacingOccurrences(of: "Bearer ", with: "")
        let corps = r.httpBody.flatMap { try? JSONSerialization.jsonObject(with: $0) } as? [String: Any] ?? [:]
        func rendre(_ code: Int, _ texte: String, _ entetes: [String: String] = [:]) -> (Data, HTTPURLResponse) {
            (Data(texte.utf8), HTTPURLResponse(url: r.url!, statusCode: code, httpVersion: nil, headerFields: entetes)!)
        }
        journal.append("\(r.httpMethod ?? "") \(chemin) \(jeton)")
        switch chemin {
        case "/app/jeton":
            if corps["sorte"] as? String == "code" {
                acces.insert("AC")
                return rendre(200, #"{"acces":"AC","renouvellement":"RC","expire_dans":3600}"#)
            }
            guard corps["jeton"] as? String == renouvellement else { return rendre(400, #"{"error":"invalid_grant"}"#) }
            return rendre(200, neufs())
        case "/app/revoquer":
            revoques.append(corps["jeton"] as? String ?? "?")
            return rendre(200, "{}")
        default:
            guard acces.contains(jeton) else { return rendre(401, #"{"error":"jeton"}"#) }
        }
        if let refus { return rendre(refus.code, #"{"error":"\#(refus.message)"}"#, refus.attente.map { ["Retry-After": $0] } ?? [:]) }
        switch chemin {
        case "/compte/mot-de-passe":
            acces = []
            let reponse = neufs()
            while retenu { try await Task.sleep(nanoseconds: 1_000_000) }
            if perdre { throw URLError(.networkConnectionLost) }
            return rendre(200, reponse)
        case "/moi":
            if moiPerdu { throw URLError(.networkConnectionLost) }
            return rendre(200, #"{"id":\#(moi),"a_mot_de_passe":false}"#)
        case "/compte/suppression": return rendre(204, "")
        default: return rendre(200, #"{"n":1}"#)
        }
    }
}

@Suite struct CompteTests {
    private let serveur = ServeurCompte()
    private let coffre = CoffreEspion(renouvellement: "R0")

    private func api() -> ClientAPI {
        ClientAPI(base: URL(string: "https://survol.test")!, transport: serveur, coffre: coffre, cache: Cache(dossier: dossierTemporaire()))
    }

    private func renouvellements() async -> Int { await serveur.journal.filter { $0.hasPrefix("POST /app/jeton") }.count }

    // MARK: Refus

    @Test func unMotDePasseFauxNeDeconnectePasEtNeRenouvelleRien() async throws {
        let api = api()
        try await api.regler("GET", "/compte")
        await serveur.refuser(403, "incorrect")
        await #expect(throws: RefusCompte(code: 403, message: "incorrect")) { try await api.changerMotDePasse(actuel: "a", nouveau: "b") }
        await #expect(throws: RefusCompte(code: 403, message: "incorrect")) { try await api.regler("POST", "/compte/suppression") }
        #expect(await renouvellements() == 1, "seulement celui du départ")
        #expect(coffre.valeur(.renouvellement) == "R1")
    }

    @Test func unRefusGardeSonAttente() async throws {
        await serveur.refuser(429, "trop", attente: "361")
        await #expect(throws: RefusCompte(code: 429, message: "trop", attente: 361)) { try await api().regler("DELETE", "/appareils/web-1") }
        #expect(RefusCompte(code: 429, message: "", attente: 361).phrase.contains("7 minutes"))
        #expect(RefusCompte(code: 429, message: "", attente: 20).phrase.contains("une minute"))
        #expect(RefusCompte(code: 429, message: "").phrase.contains("quelques minutes"))
        #expect(RefusCompte(code: 409, message: "C'est ce téléphone").phrase == "C'est ce téléphone")
    }

    // MARK: Mot de passe

    /// Une autre demande reçoit 401 pendant l'appel : elle attend les jetons neufs, sans présenter l'ancien.
    @Test func lesAutresDemandesAttendentLesJetonsNeufs() async throws {
        let api = api()
        try await api.regler("GET", "/compte")
        await serveur.regler(retenu: true)
        let changement = Task { try await api.changerMotDePasse(actuel: "a", nouveau: "b") }
        try await serveur.attendre("POST /compte/mot-de-passe A1")
        let autre = Task { try await api.regler("GET", "/tasks") }
        try await serveur.attendre("GET /tasks A1")
        try await Task.sleep(nanoseconds: 20_000_000)
        #expect(await renouvellements() == 1)
        await serveur.regler(retenu: false)
        try await changement.value
        _ = try await autre.value
        #expect(await renouvellements() == 1, "aucun renouvellement pendant l'appel")
        #expect(await serveur.journal.last == "GET /tasks A2")
        #expect(coffre.valeur(.renouvellement) == "R2")
    }

    @Test func unAccesPerimeSeRenouvellePuisLeMotDePasseChange() async throws {
        let api = api()
        try await api.regler("GET", "/compte")
        await serveur.perimerLesAcces()
        try await api.changerMotDePasse(actuel: "a", nouveau: "b")
        #expect(await renouvellements() == 2)
        #expect(coffre.valeur(.renouvellement) == "R3")
    }

    /// La réponse s'est perdue : les anciens jetons sont morts, la demande suivante le découvre et déconnecte.
    @Test func reponsePerdue() async throws {
        let api = api()
        await serveur.regler(perdre: true)
        await #expect(throws: ErreurSurvol.horsLigne) { try await api.changerMotDePasse(actuel: "a", nouveau: "b") }
        await #expect(throws: ErreurSurvol.deconnecte) { try await api.regler("GET", "/compte") }
    }

    /// Déconnecté pendant l'appel : les jetons neufs ne se rangent pas, ils se révoquent.
    @Test func deconnecteePendantLAppel() async throws {
        let api = api()
        await serveur.regler(retenu: true)
        let changement = Task { try await api.changerMotDePasse(actuel: "a", nouveau: "b") }
        try await serveur.attendre("POST /compte/mot-de-passe A1")
        await api.deconnecter()
        await serveur.regler(retenu: false)
        await #expect(throws: CancellationError.self) { try await changement.value }
        #expect(coffre.valeur(.renouvellement) == nil)
        #expect(await serveur.revoques.contains("R2"))
    }

    @Test func ceQuiManqueAuNouveauMotDePasse() {
        #expect(NouveauMotDePasse.manque(actuel: "", nouveau: "douze-signes", confirmation: "douze-signes") != nil)
        #expect(NouveauMotDePasse.manque(actuel: "a", nouveau: "onze-signes", confirmation: "onze-signes") != nil)
        #expect(NouveauMotDePasse.manque(actuel: "a", nouveau: "douze-signes", confirmation: "Douze-signes") != nil)
        #expect(NouveauMotDePasse.manque(actuel: "a", nouveau: "douze-signes", confirmation: "douze-signes") == nil)
    }

    // MARK: Suppression après une reconnexion

    @Test func leMemeCompteSeSupprimeAvecLeJetonNeuf() async throws {
        try await api().supprimerLeCompte(1, code: "c", verificateur: "v")
        #expect(await serveur.journal == ["POST /app/jeton ", "GET /moi AC", "POST /compte/suppression AC"])
        #expect(coffre.valeur(.renouvellement) == "R0")
    }

    @Test func unAutreCompteNEstPasSupprime() async throws {
        await serveur.regler(moi: 2)
        do {
            try await api().supprimerLeCompte(1, code: "c", verificateur: "v")
            Issue.record("un autre compte a été supprimé")
        } catch let refus as RefusCompte { #expect(refus.code == 409) }
        let journal = await serveur.journal
        #expect(!journal.contains { $0.contains("suppression") })
        #expect(await serveur.revoques == ["RC"])
        #expect(coffre.valeur(.renouvellement) == "R0", "la session en place ne bouge pas")
    }

    /// Coupé avant la demande de suppression : aucun doute, rien n'est parti.
    @Test func uneCoupureAvantLaSuppressionNeLaissePasDeDoute() async throws {
        await serveur.regler(moiPerdu: true)
        do {
            try await api().supprimerLeCompte(1, code: "c", verificateur: "v")
            Issue.record("la coupure n'est pas remontée")
        } catch let refus as RefusCompte { #expect(refus.code == 0) }
        let journal = await serveur.journal
        #expect(!journal.contains { $0.contains("suppression") })
        #expect(await serveur.revoques == ["RC"])
    }

    @Test func laReconnexionSeDemandeAuServeur() throws {
        let base = try #require(URL(string: "https://survol.test"))
        #expect(DemandeConnexion(base: base, canal: .store, reauth: true)?.url.query?.contains("reauth=1") == true)
        #expect(DemandeConnexion(base: base, canal: .store)?.url.query?.contains("reauth") == false)
    }

    // MARK: Modèles, essai, cadrage

    @Test func leCompteSeDecode() throws {
        let c = try JSONDecoder().decode(CompteSurvol.self, from: Data(#"""
        {"nom_utilisateur":"lina","nom_modifiable_le":"2027-01-12T08:00:00+01:00","visibilite":{"trouvable":true,"photo_annuaire":null,"messages_lus":false}}
        """#.utf8))
        #expect(c.nom_modifiable_le?.jour == Jour("2027-01-12"))
        #expect(c.visibilite.photo_annuaire == nil)
        #expect(c.visibilite.messages_lus == false)
    }

    @Test func lEssaiSuitLeContrat() async throws {
        let api = ClientAPI(base: URL(string: "https://essai.test")!, transport: TransportEssai(), coffre: CoffreMemoire(renouvellement: "essai"),
                            cache: Cache(dossier: dossierTemporaire()))
        let change = try JSONDecoder().decode(CompteSurvol.self, from: try await api.regler("PUT", "/compte/nom-utilisateur", corps: Data(#"{"nom":"lina"}"#.utf8)))
        #expect(change.nom_utilisateur == "lina")
        #expect(change.nom_modifiable_le != nil)
        // Allumer un module ne fait pas oublier que ce compte a un mot de passe.
        try await api.regler("PUT", "/settings/modules/minuteur", corps: Data(#"{"enabled":true}"#.utf8))
        let moi = try await api.regler("GET", "/moi")
        #expect(try JSONDecoder().decode(Titulaire.self, from: moi).a_mot_de_passe)
        try await api.regler("DELETE", "/appareils/web-1")
        await #expect(throws: RefusCompte.self) { try await api.regler("DELETE", "/appareils/app-1") }
        let restent = try JSONDecoder().decode([Appareil].self, from: try await api.regler("GET", "/appareils"))
        #expect(restent.map(\.id) == ["app-1", "web-2"])
        try await api.regler("PUT", "/settings/avatar", corps: Data([1]), type: "image/jpeg")
        await #expect(throws: RefusCompte.self) { try await api.changerMotDePasse(actuel: "faux", nouveau: "x") }
        try await api.changerMotDePasse(actuel: "bon", nouveau: "x")
    }

    @Test func leCadrageResteDansLaPhoto() {
        var c = Cadrage(image: CGSize(width: 400, height: 200))
        #expect(c.carre == CGRect(x: 100, y: 0, width: 200, height: 200))
        c.glisser(dx: 50, dy: 50, cadre: 100)
        #expect(c.carre == CGRect(x: 0, y: 0, width: 200, height: 200), "la photo suit le doigt, puis s'arrête au bord")
        c.zoomer(2)
        #expect(c.carre == CGRect(x: 50, y: 50, width: 100, height: 100))
        c.glisser(dx: -1000, dy: 0, cadre: 100)
        #expect(c.carre.maxX == 400)
        c.zoomer(0.2)
        #expect(c.zoom == 1)
        #expect(c.carre.maxX == 400)
    }
}
