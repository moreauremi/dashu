import Foundation
import Testing
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import SurvolKit

/// Les fichiers posés sur le téléphone, et les appels bruts de `ClientAPI` (envois, téléchargements).
@Suite struct FichiersLocauxTests {
    func cache() -> URL { dossierTemporaire().appendingPathComponent("cache-v1/courant", isDirectory: true) }

    @Test func leFichierOuvertResteDansSonDossier() {
        let c = cache()
        let locaux = FichiersLocaux(cache: c)
        let u = locaux.destination(id: 7, modifie: 1_800_000_000, nom: "../../../etc/passwd")
        #expect(u.path.hasPrefix(locaux.ouverts.path + "/7-1800000000/"))
        #expect(u.lastPathComponent == "passwd")
        #expect(locaux.destination(id: 7, modifie: 1, nom: ".hidden").lastPathComponent == "hidden")
        #expect(locaux.ouverts.path.hasPrefix(c.path), "dans le cache : la déconnexion l'emporte")
    }

    @Test func lesFichiersOuvertsSEffacentSansToucherAuxEnvois() throws {
        let locaux = FichiersLocaux(cache: cache())
        let cible = locaux.destination(id: 1, modifie: 1, nom: "a.pdf")
        try locaux.preparer(cible.deletingLastPathComponent())
        try Data("x".utf8).write(to: cible)
        try locaux.preparer(locaux.envois)
        try Data("y".utf8).write(to: locaux.envois.appendingPathComponent("garde"))
        locaux.purgerOuverts()
        #expect(!FileManager.default.fileExists(atPath: cible.path))
        #expect(!FileManager.default.fileExists(atPath: locaux.ouverts.path))
        #expect(FileManager.default.fileExists(atPath: locaux.envois.appendingPathComponent("garde").path), "un envoi en cours survit au lancement")
        locaux.purgerOuverts() // rien à effacer : sans erreur
    }

    @Test func unNouveauClientEffaceLesFichiersOuverts() throws {
        let c = cache()
        let locaux = FichiersLocaux(cache: c)
        let cible = locaux.destination(id: 1, modifie: 1, nom: "a.pdf")
        try locaux.preparer(cible.deletingLastPathComponent())
        try Data("x".utf8).write(to: cible)
        try locaux.preparer(locaux.envois)
        try Data("y".utf8).write(to: locaux.envois.appendingPathComponent("garde"))
        _ = ClientAPI(base: URL(string: "https://survol.test")!, transport: TransportScript { _ in (200, "{}") },
                      coffre: CoffreMemoire(renouvellement: "R0"), cache: Cache(dossier: c))
        #expect(!FileManager.default.fileExists(atPath: cible.path), "au lancement, plus rien d'ouvert la veille")
        #expect(FileManager.default.fileExists(atPath: locaux.envois.appendingPathComponent("garde").path), "mais les envois reprennent")
    }

    @Test func laDeconnexionEmporteTout() throws {
        let c = cache()
        let locaux = FichiersLocaux(cache: c)
        let cible = locaux.destination(id: 1, modifie: 1, nom: "a.pdf")
        try locaux.preparer(cible.deletingLastPathComponent())
        try Data("x".utf8).write(to: cible)
        let source = try fichierDe(Data("contenu".utf8))
        let journal = JournalEnvois(fichiers: locaux)
        _ = try journal.ajouter(copiant: source, nom: "b.txt", espace: "perso", dossier: nil, compte: 1)
        try Cache(dossier: c).effacer()
        #expect(!FileManager.default.fileExists(atPath: c.path))
        #expect(try journal.lister(compte: 1).isEmpty)
    }

    @Test func leJournalGardeLesEnvoisEtLeurCopie() throws {
        let locaux = FichiersLocaux(cache: cache())
        let journal = JournalEnvois(fichiers: locaux)
        #expect(try journal.lister(compte: 1).isEmpty)
        let source = try fichierDe(Data("bonjour".utf8))
        let a = try journal.ajouter(copiant: source, nom: "../photo.jpg", espace: "ecole", dossier: 3, compte: 1)
        let b = try journal.ajouter(copiant: source, nom: "autre.txt", espace: "perso", dossier: nil, compte: 1)
        #expect(a.taille == 7 && a.nom == "photo.jpg")
        #expect(FileManager.default.fileExists(atPath: source.path), "la source n'est pas déplacée")
        #expect(try Data(contentsOf: journal.fichier(de: a)) == Data("bonjour".utf8))
        #expect(try journal.lister(compte: 1).map(\.id) == [a.id, b.id])
        journal.noterUpload("u9", pour: a)
        #expect(try journal.lister(compte: 1).first?.upload == "u9")
        journal.retirer(a)
        #expect(try journal.lister(compte: 1).map(\.id) == [b.id])
        #expect(!FileManager.default.fileExists(atPath: journal.fichier(de: a).path), "la copie part avec l'envoi")
        // Une copie disparue : l'envoi est écarté au lieu de planter.
        try FileManager.default.removeItem(at: journal.fichier(de: b))
        #expect(try journal.lister(compte: 1).isEmpty)
    }
}

/// Un transport qui joue des réponses d'API à la demande, avec son propre `/app/jeton`.
final class TransportScript: Transport, @unchecked Sendable {
    private let verrou = NSLock()
    private var _vues: [URLRequest] = []
    private var _jetons = 0
    private let repondre: @Sendable (URLRequest) -> (Int, String)
    init(_ repondre: @escaping @Sendable (URLRequest) -> (Int, String)) { self.repondre = repondre }
    var vues: [URLRequest] { verrou.lock(); defer { verrou.unlock() }; return _vues }

    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        var code = 200
        var corps = ""
        if r.url?.path == "/app/jeton" {
            let n = verrou.withLock { _jetons += 1; return _jetons }
            corps = #"{"acces":"a\#(n)","renouvellement":"R\#(n)","expire_dans":3600}"#
        } else {
            verrou.withLock { _vues.append(r) }
            (code, corps) = repondre(r)
        }
        return (Data(corps.utf8), HTTPURLResponse(url: r.url!, statusCode: code, httpVersion: nil, headerFields: nil)!)
    }
}

@Suite struct AppelsBrutsTests {
    func api(_ t: TransportScript) -> ClientAPI {
        ClientAPI(base: URL(string: "https://survol.test")!, transport: t, coffre: CoffreMemoire(renouvellement: "R0"),
                  cache: Cache(dossier: dossierTemporaire()))
    }

    static let fichierJSON = #"{"id":9,"name":"a.bin","mime":"application/octet-stream","size":3,"space":"ecole","folder":null,"tags":[],"temporary":false,"expires_at":null,"created_at":"2026-12-22T10:00:00+01:00","updated_at":"2026-12-22T10:00:00+01:00"}"#

    @Test func unMorceauEstEnvoyeEnOctetsBruts() async throws {
        let t = TransportScript { _ in (200, #"{"received":3}"#) }
        let r = try await api(t).envoyerMorceau("u1", offset: 0, octets: Data([1, 2, 3]))
        #expect(r == .recu(3))
        let requete = try #require(t.vues.first)
        #expect(requete.httpMethod == "PUT")
        #expect(requete.url?.path == "/api/app/v1/files/uploads/u1")
        #expect(requete.url?.query == "offset=0")
        #expect(requete.httpBody == Data([1, 2, 3]))
        #expect(requete.value(forHTTPHeaderField: "Content-Type") == "application/octet-stream")
        #expect(requete.value(forHTTPHeaderField: "Authorization") == "Bearer a1")
    }

    @Test func lesTroisReponsesDUnMorceau() async throws {
        let reponses = [(201, Self.fichierJSON), (409, #"{"error":"autre morceau attendu","received":2}"#), (200, #"{"received":5}"#)]
        for (code, corps) in reponses {
            let t = TransportScript { _ in (code, corps) }
            let r = try await api(t).envoyerMorceau("u1", offset: 0, octets: Data([1]))
            switch code {
            case 201: #expect(r == .termine(try JSONDecoder().decode(Fichier.self, from: Data(Self.fichierJSON.utf8))))
            case 409: #expect(r == .attendu(2))
            default: #expect(r == .recu(5))
            }
        }
    }

    @Test func lesRefusDuServeurGardentSonMessage() async throws {
        let message = "Espace plein : 2 Go utilisés sur 2 Go."
        let t = TransportScript { _ in (413, #"{"error":"\#(message)"}"#) }
        await #expect(throws: ErreurSurvol.refus(code: 413, message: message)) {
            _ = try await self.api(t).envoyerMorceau("u1", offset: 0, octets: Data([1]))
        }
        let t2 = TransportScript { _ in (503, #"{"error":"coupé"}"#) }
        await #expect(throws: ErreurSurvol.indisponible("coupé")) {
            _ = try await self.api(t2).envoyerMorceau("u1", offset: 0, octets: Data([1]))
        }
    }

    @Test func unJetonRefuseEstRenouveleUneFois() async throws {
        let t = TransportScript { r in r.value(forHTTPHeaderField: "Authorization") == "Bearer a1" ? (401, #"{"error":"jeton"}"#) : (200, #"{"received":1}"#) }
        let r = try await api(t).envoyerMorceau("u1", offset: 0, octets: Data([1]))
        #expect(r == .recu(1))
        #expect(t.vues.count == 2)
        #expect(t.vues.last?.value(forHTTPHeaderField: "Authorization") == "Bearer a2")
    }

    @Test func ouvrirUnEnvoi() async throws {
        let t = TransportScript { _ in (201, #"{"upload":"abc","chunk_max":67108864}"#) }
        let o = try await api(t).ouvrirEnvoi(NouvelEnvoi(name: "a.pdf", size: 10, folder: 4))
        #expect(o == EnvoiOuvert(upload: "abc", chunk_max: 67_108_864))
        let corps = try #require(t.vues.first?.httpBody)
        let objet = try #require(try JSONSerialization.jsonObject(with: corps) as? [String: Any])
        #expect(objet["folder"] as? Int == 4 && objet["name"] as? String == "a.pdf")
        #expect(t.vues.first?.value(forHTTPHeaderField: "Content-Type") == "application/json")
    }

    @Test func uneRequetePourTelecharger() async throws {
        let t = TransportScript { _ in (200, "{}") }
        let a = api(t)
        let r = try await a.requeteAuthentifiee("/files/7/download")
        #expect(r.url?.absoluteString == "https://survol.test/api/app/v1/files/7/download")
        #expect(r.httpMethod == "GET" && r.value(forHTTPHeaderField: "Authorization") == "Bearer a1")
        let apres = try await a.requeteAuthentifiee("/files/7/download", apresRefus: true)
        #expect(apres.value(forHTTPHeaderField: "Authorization") == "Bearer a2", "après un 401, un jeton neuf")
    }

    @Test func leCacheDuCompteEstCeluiDuClient() async {
        let d = dossierTemporaire()
        let a = ClientAPI(base: URL(string: "https://survol.test")!, transport: TransportScript { _ in (200, "{}") },
                          coffre: CoffreMemoire(renouvellement: "R0"), cache: Cache(dossier: d))
        #expect(a.dossierDuCache == d)
    }
}
