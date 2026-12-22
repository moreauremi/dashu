import Foundation
import Testing
@testable import SurvolKit

@Suite struct OutilsTests {
    // MARK: PKCE et SHA-256

    func hex(_ d: Data) -> String { d.map { String(format: "%02x", $0) }.joined() }

    @Test func sha256VecteursDuNIST() {
        #expect(hex(SHA256.empreinte(Data())) == "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        #expect(hex(SHA256.empreinte(Data("abc".utf8))) == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        // 56 octets : le remplissage déborde sur un second bloc.
        #expect(hex(SHA256.empreinte(Data("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq".utf8)))
                == "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1")
        #expect(hex(SHA256.empreinte(Data(repeating: 0x61, count: 1000))) == "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3")
    }

    @Test func pkceVecteurDeLaRFC7636() {
        let p = PKCE(verificateur: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk")
        #expect(p.defi == "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM")
    }

    @Test func pkceAleatoireRespecteLaRFC() {
        let a = PKCE(), b = PKCE()
        #expect(a.verificateur != b.verificateur)
        #expect(a.verificateur.count == 43)
        let permis = Set("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")
        #expect(a.verificateur.allSatisfy { permis.contains($0) })
        #expect(a.defi.count == 43)
        #expect(a.defi == PKCE(verificateur: a.verificateur).defi)
    }

    @Test func demandeDeConnexionEtRetour() throws {
        let d = try #require(DemandeConnexion(base: URL(string: "https://survol.test")!, canal: .essai))
        let items = URLComponents(url: d.url, resolvingAgainstBaseURL: false)!
        #expect(items.path == "/app/connexion")
        #expect(items.queryItems?.first { $0.name == "defi" }?.value == d.pkce.defi)
        #expect(items.queryItems?.first { $0.name == "canal" }?.value == "essai")
        let bon = URL(string: "dev.survol.app:/retour?code=abc&etat=\(d.etat)")!
        #expect(try d.code(retour: bon) == "abc")
        #expect(throws: ErreurConnexion.etatInvalide) { try d.code(retour: URL(string: "dev.survol.app:/retour?code=abc&etat=autre")!) }
        #expect(throws: ErreurConnexion.etatInvalide) { try d.code(retour: URL(string: "dev.survol.app:/retour?code=abc")!) }
        #expect(throws: ErreurConnexion.codeAbsent) { try d.code(retour: URL(string: "dev.survol.app:/retour?etat=\(d.etat)")!) }
        #expect(throws: ErreurConnexion.refuse("access_denied")) { try d.code(retour: URL(string: "dev.survol.app:/retour?error=access_denied")!) }
    }

    // MARK: Versions

    @Test func versionsSeComparentNombreParNombre() throws {
        let v = { (s: String) in VersionApp(s)! }
        #expect(v("1.10") > v("1.9"))
        #expect(v("1.0") == v("1"))
        #expect(v("1.0.1") > v("1.0"))
        #expect(v("2.0") > v("1.99.99"))
        #expect(VersionApp("1.a") == nil)
        #expect(VersionApp("") == nil)
        #expect(VersionApp("1..2") == nil)
        let moi = try JSONDecoder().decode(Moi.self, from: Data(#"{"id":1,"email":"a@b","nom":"A","ecole":null,"lecture_seule":false,"message":null,"modules_coupes":[],"version_min":"1.10"}"#.utf8))
        #expect(moi.exigeMiseAJour(depuis: v("1.9")))
        #expect(!moi.exigeMiseAJour(depuis: v("1.10")))
        #expect(!moi.exigeMiseAJour(depuis: v("2.0")))
    }

    // MARK: Cache

    @Test func cacheEcritLitEtEfface() throws {
        let d = dossierTemporaire()
        defer { try? FileManager.default.removeItem(at: d) }
        let c = Cache(dossier: d.appendingPathComponent("cache-v1/12"))
        #expect(c.lire(cle: "/tasks") == nil)
        let date = Date(timeIntervalSince1970: 1_800_000_000)
        try c.ecrire(Data("{\"n\":\n1}".utf8), cle: "/tasks", date: date) // un saut de ligne dans le corps
        #expect(c.lire(cle: "/tasks")?.octets == Data("{\"n\":\n1}".utf8))
        #expect(c.lire(cle: "/tasks")?.date == date)
        #expect(c.lire(cle: "/tasks?status=all") == nil, "une autre clé est un autre fichier")
        try c.ecrire(Data("[]".utf8), cle: "/tasks", date: date.addingTimeInterval(60))
        #expect(c.lire(cle: "/tasks")?.octets == Data("[]".utf8), "l'écriture remplace")
        try c.effacer()
        #expect(c.lire(cle: "/tasks") == nil)
        #expect(!FileManager.default.fileExists(atPath: c.dossier.path))
        try c.effacer() // effacer deux fois ne plante pas
    }

    @Test func cacheIgnoreUnFichierAbime() throws {
        let d = dossierTemporaire()
        defer { try? FileManager.default.removeItem(at: d) }
        let c = Cache(dossier: d)
        try c.ecrire(Data("[]".utf8), cle: "/tasks", date: Date())
        for f in try FileManager.default.contentsOfDirectory(atPath: d.path) where f.hasSuffix(".json") {
            try Data("pas du json".utf8).write(to: d.appendingPathComponent(f))
        }
        #expect(c.lire(cle: "/tasks") == nil)
    }

    @Test func cachePerimeApres30JoursSansContact() throws {
        let d = dossierTemporaire()
        defer { try? FileManager.default.removeItem(at: d) }
        let c = Cache(dossier: d.appendingPathComponent("compte"))
        let t0 = Date(timeIntervalSince1970: 1_800_000_000)
        #expect(!c.effacerSiPerime(maintenant: t0), "jamais de contact noté : rien à effacer")
        try c.ecrire(Data("[]".utf8), cle: "/tasks", date: t0)
        c.noterContact(t0)
        #expect(!c.effacerSiPerime(maintenant: t0.addingTimeInterval(29 * 86_400)))
        #expect(c.lire(cle: "/tasks") != nil)
        #expect(c.effacerSiPerime(maintenant: t0.addingTimeInterval(31 * 86_400)))
        #expect(c.lire(cle: "/tasks") == nil)
    }

    #if canImport(Darwin)
    @Test func cacheEstHorsSauvegarde() throws {
        let d = dossierTemporaire()
        defer { try? FileManager.default.removeItem(at: d) }
        let c = Cache(dossier: d.appendingPathComponent("compte"))
        try c.ecrire(Data("[]".utf8), cle: "/tasks", date: Date())
        #expect(try c.dossier.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup == true)
    }
    #endif

    @Test func dossierDuCompte() {
        #expect(Cache.dossier(racine: URL(fileURLWithPath: "/x"), compte: "12").path == "/x/cache-v1/12")
    }
}
