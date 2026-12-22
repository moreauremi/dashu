import Foundation
import Testing
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import SurvolKit

/// Un faux serveur d'envois : garde les octets reçus, refuse un `offset` qui n'est pas le bon, joue des pannes à la demande.
actor FauxEnvoi: ServeurEnvoi {
    let taille: Int
    let chunkMax: Int
    var contenu = Data()
    var ouvertures: [NouvelEnvoi] = []
    var appels: [(offset: Int, octets: Int)] = []
    /// Jouées une par appel, avant tout le reste.
    var pannes: [ErreurSurvol] = []
    /// L'envoi n'existe plus chez le serveur.
    var inconnu = false
    /// Répond toujours « reprends à 0 ».
    var toujoursAttendu = false
    /// Le fichier est déjà rangé : tout morceau rend le même.
    var fini = false
    var delai: Duration?

    init(taille: Int, chunkMax: Int = 64 * 1024 * 1024, dejaRecu: Data = Data()) {
        self.taille = taille
        self.chunkMax = chunkMax
        contenu = dejaRecu
    }

    func regler(pannes: [ErreurSurvol] = [], inconnu: Bool = false, toujoursAttendu: Bool = false, delai: Duration? = nil) {
        self.pannes = pannes
        self.inconnu = inconnu
        self.toujoursAttendu = toujoursAttendu
        self.delai = delai
    }

    func finir() { fini = true }

    func ouvrirEnvoi(_ demande: NouvelEnvoi) async throws -> EnvoiOuvert {
        ouvertures.append(demande)
        contenu = Data()
        inconnu = false
        return EnvoiOuvert(upload: "u2", chunk_max: chunkMax)
    }

    func envoyerMorceau(_ envoi: String, offset: Int, octets: Data) async throws -> ReponseMorceau {
        appels.append((offset, octets.count))
        if let delai { try await Task.sleep(for: delai) }
        if !pannes.isEmpty { throw pannes.removeFirst() }
        if fini { return .termine(unFichier(taille)) }
        if inconnu { throw ErreurSurvol.refus(code: 404, message: "introuvable") }
        if toujoursAttendu { return .attendu(0) }
        if offset != contenu.count { return .attendu(contenu.count) }
        contenu.append(octets)
        if contenu.count >= taille { return .termine(unFichier(taille)) }
        return .recu(contenu.count)
    }
}

func unFichier(_ taille: Int) -> Fichier {
    let h = Horodatage("2026-12-22T10:00:00+01:00")!
    return Fichier(id: 42, name: "a.bin", mime: "application/octet-stream", size: taille, space: "ecole", folder: nil, tags: [],
                   temporary: false, expires_at: nil, created_at: h, updated_at: h)
}

func fichierDe(_ octets: Data) throws -> URL {
    let u = dossierTemporaire().appendingPathComponent("source.bin")
    try octets.write(to: u)
    return u
}

/// Collecte les rappels (`@Sendable`) du téléverseur.
final class Releves: @unchecked Sendable {
    private let verrou = NSLock()
    private var _progres: [Int] = []
    private var _ouverts: [String] = []
    func progres(_ n: Int) { verrou.lock(); _progres.append(n); verrou.unlock() }
    func ouvert(_ id: String) { verrou.lock(); _ouverts.append(id); verrou.unlock() }
    var tousLesProgres: [Int] { verrou.lock(); defer { verrou.unlock() }; return _progres }
    var ouverts: [String] { verrou.lock(); defer { verrou.unlock() }; return _ouverts }
}

@Suite struct TeleverseurTests {
    let vite: [Duration] = [.milliseconds(1), .milliseconds(1)]

    func octets(_ n: Int) -> Data { Data((0..<n).map { UInt8($0 % 251) }) }

    func envoi(_ taille: Int, upload: String? = nil) -> EnvoiEnAttente {
        EnvoiEnAttente(nom: "a.bin", taille: taille, espace: "ecole", dossier: 2, local: "x", upload: upload)
    }

    @Test func unFichierPartEnMorceaux() async throws {
        let contenu = octets(25)
        let faux = FauxEnvoi(taille: 25)
        let r = Releves()
        let f = try await Televerseur(serveur: faux, morceau: 10, attentes: vite)
            .envoyer(envoi(25), depuis: fichierDe(contenu), ouvert: r.ouvert, progression: r.progres)
        #expect(f.id == 42)
        #expect(await faux.contenu == contenu, "tous les octets, dans l'ordre")
        #expect(await faux.appels.map(\.offset) == [0, 10, 20])
        #expect(await faux.appels.map(\.octets) == [10, 10, 5])
        #expect(r.ouverts == ["u2"])
        #expect(r.tousLesProgres == [0, 10, 20, 25], "la progression ne recule jamais et finit à la taille")
        let ouverture = try #require(await faux.ouvertures.first)
        #expect(ouverture.folder == 2 && ouverture.space == nil, "le dossier donne l'espace : on n'envoie que lui")
    }

    @Test func unEnvoiALaRacineDUnEspaceDitSonEspace() async throws {
        let faux = FauxEnvoi(taille: 3)
        var e = envoi(3)
        e.dossier = nil
        _ = try await Televerseur(serveur: faux, attentes: vite).envoyer(e, depuis: fichierDe(octets(3)), ouvert: { _ in }, progression: { _ in })
        let ouverture = try #require(await faux.ouvertures.first)
        #expect(ouverture.space == "ecole" && ouverture.folder == nil)
    }

    @Test func leServeurLimiteLaTailleDesMorceaux() async throws {
        let faux = FauxEnvoi(taille: 10, chunkMax: 4)
        _ = try await Televerseur(serveur: faux, morceau: 100, attentes: vite)
            .envoyer(envoi(10), depuis: fichierDe(octets(10)), ouvert: { _ in }, progression: { _ in })
        #expect(await faux.appels.map(\.octets) == [4, 4, 2])
    }

    @Test func uneCoupureReprendLaOuLeServeurEnEst() async throws {
        let contenu = octets(25)
        // Le serveur a gardé 10 octets d'un envoi interrompu.
        let faux = FauxEnvoi(taille: 25, dejaRecu: contenu.prefix(10))
        let r = Releves()
        _ = try await Televerseur(serveur: faux, morceau: 10, attentes: vite)
            .envoyer(envoi(25, upload: "u1"), depuis: fichierDe(contenu), ouvert: r.ouvert, progression: r.progres)
        #expect(await faux.contenu == contenu)
        #expect(await faux.ouvertures.isEmpty, "l'envoi existe : on ne le rouvre pas")
        let appels = await faux.appels
        #expect(appels.first?.offset == 26 && appels.first?.octets == 0, "d'abord, on demande où il en est")
        #expect(appels.dropFirst().map(\.offset) == [10, 20], "puis on reprend à 10 : rien n'est renvoyé")
        #expect(r.ouverts.isEmpty)
        #expect(r.tousLesProgres.first == 10)
    }

    /// La réponse du dernier morceau s'était perdue : le serveur redit le fichier, rien n'est renvoyé.
    @Test func unEnvoiDejaRangeNeRepartPas() async throws {
        let faux = FauxEnvoi(taille: 12)
        await faux.finir()
        let r = Releves()
        let f = try await Televerseur(serveur: faux, morceau: 10, attentes: vite)
            .envoyer(envoi(12, upload: "u1"), depuis: fichierDe(octets(12)), ouvert: r.ouvert, progression: r.progres)
        #expect(f.id == 42)
        #expect(await faux.ouvertures.isEmpty)
        #expect(await faux.appels.map(\.octets) == [0])
    }

    /// Un serveur sans mémoire des envois finis répond 404 : l'app ne renvoie pas seule un fichier sans doute arrivé.
    @Test func uneFinSansReponseNeRepartPasSeule() async throws {
        let faux = FauxEnvoi(taille: 12)
        await faux.regler(pannes: [.horsLigne, .refus(code: 404, message: "introuvable")])
        let source = try fichierDe(octets(12))
        let fin = Releves()
        await #expect(throws: ErreurEnvoi.peutEtreArrive) {
            _ = try await Televerseur(serveur: faux, morceau: 20, attentes: vite)
                .envoyer(envoi(12), depuis: source, ouvert: { _ in }, finPartie: { fin.progres(1) }, progression: { _ in })
        }
        #expect(fin.tousLesProgres == [1])

        await faux.regler(inconnu: true)
        var partie = envoi(12, upload: "u2")
        partie.fini = true
        let relance = partie
        await #expect(throws: ErreurEnvoi.peutEtreArrive) {
            _ = try await Televerseur(serveur: faux, morceau: 20, attentes: vite)
                .envoyer(relance, depuis: source, ouvert: { _ in }, progression: { _ in })
        }
        #expect(await faux.ouvertures.count == 1, "au lancement suivant, rien ne se rouvre")
    }

    @Test func unEnvoiAbandonneRecommenceDeZero() async throws {
        let contenu = octets(12)
        let faux = FauxEnvoi(taille: 12)
        await faux.regler(inconnu: true)
        let r = Releves()
        _ = try await Televerseur(serveur: faux, morceau: 10, attentes: vite)
            .envoyer(envoi(12, upload: "vieux"), depuis: fichierDe(contenu), ouvert: r.ouvert, progression: r.progres)
        #expect(await faux.ouvertures.count == 1)
        #expect(r.ouverts == ["u2"])
        #expect(await faux.contenu == contenu)
    }

    @Test func leReseauQuiManqueEstRetente() async throws {
        let faux = FauxEnvoi(taille: 5)
        await faux.regler(pannes: [.horsLigne, .indisponible("trop de demandes")])
        _ = try await Televerseur(serveur: faux, attentes: vite).envoyer(envoi(5), depuis: fichierDe(octets(5)), ouvert: { _ in }, progression: { _ in })
        #expect(await faux.contenu == octets(5))
    }

    @Test func troisPannesDeSuiteArretentLEnvoiSansLePerdre() async throws {
        let faux = FauxEnvoi(taille: 5)
        // L'ouverture réussit, puis le premier morceau échoue 3 fois de suite pour 2 attentes.
        await faux.regler(pannes: [.horsLigne, .horsLigne, .horsLigne])
        let r = Releves()
        await #expect(throws: ErreurSurvol.horsLigne) {
            _ = try await Televerseur(serveur: faux, attentes: vite).envoyer(self.envoi(5), depuis: fichierDe(self.octets(5)), ouvert: r.ouvert, progression: r.progres)
        }
        #expect(r.ouverts == ["u2"], "l'identifiant est connu : l'écran le garde pour reprendre")
    }

    @Test func unRefusDuServeurNEstPasRetente() async throws {
        let faux = FauxEnvoi(taille: 5)
        await faux.regler(pannes: [.refus(code: 413, message: "Espace plein")])
        await #expect(throws: ErreurSurvol.refus(code: 413, message: "Espace plein")) {
            _ = try await Televerseur(serveur: faux, attentes: vite).envoyer(self.envoi(5), depuis: fichierDe(self.octets(5)), ouvert: { _ in }, progression: { _ in })
        }
        #expect(await faux.appels.count == 1)
    }

    @Test func unServeurQuiNAvancePlusEstArrete() async throws {
        let faux = FauxEnvoi(taille: 5)
        await faux.regler(toujoursAttendu: true)
        await #expect(throws: ErreurEnvoi.bloque) {
            _ = try await Televerseur(serveur: faux, attentes: vite).envoyer(self.envoi(5), depuis: fichierDe(self.octets(5)), ouvert: { _ in }, progression: { _ in })
        }
    }

    @Test func unFichierPlusCourtQuePrevuNeSEnvoiePasEnEntier() async throws {
        let faux = FauxEnvoi(taille: 20)
        await #expect(throws: ErreurEnvoi.fichierIllisible) {
            _ = try await Televerseur(serveur: faux, morceau: 100, attentes: vite).envoyer(self.envoi(20), depuis: fichierDe(self.octets(5)), ouvert: { _ in }, progression: { _ in })
        }
    }

    @Test func unFichierEffaceEstIllisible() async throws {
        let faux = FauxEnvoi(taille: 5)
        await #expect(throws: ErreurEnvoi.fichierIllisible) {
            _ = try await Televerseur(serveur: faux, attentes: vite).envoyer(self.envoi(5), depuis: URL(fileURLWithPath: "/nonexistent/x"), ouvert: { _ in }, progression: { _ in })
        }
    }

    @Test func unFichierVideSEnvoieEnUnMorceauVide() async throws {
        let faux = FauxEnvoi(taille: 0)
        let f = try await Televerseur(serveur: faux, attentes: vite).envoyer(envoi(0), depuis: fichierDe(Data()), ouvert: { _ in }, progression: { _ in })
        #expect(f.id == 42)
        #expect(await faux.appels.count == 1)
    }

    @Test func annulerArreteSansRienEnvoyerDeTravers() async throws {
        let faux = FauxEnvoi(taille: 50)
        await faux.regler(delai: .seconds(30))
        let source = try fichierDe(octets(50))
        let e = envoi(50)
        let t = Task { try await Televerseur(serveur: faux, morceau: 10, attentes: vite).envoyer(e, depuis: source, ouvert: { _ in }, progression: { _ in }) }
        try await Task.sleep(for: .milliseconds(50))
        t.cancel()
        let r = await t.result
        guard case .failure(let erreur) = r else {
            Issue.record("l'envoi annulé ne doit pas réussir")
            return
        }
        #expect(erreur is CancellationError)
        #expect(await faux.contenu.isEmpty)
    }
}
