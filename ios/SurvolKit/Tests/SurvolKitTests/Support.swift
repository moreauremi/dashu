import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import SurvolKit

struct Echo: Codable, Sendable, Equatable { let n: Int }

/// Dossier vide, à effacer à la fin du test.
func dossierTemporaire() -> URL {
    let u = FileManager.default.temporaryDirectory.appendingPathComponent("survolkit-\(UUID().uuidString)", isDirectory: true)
    try? FileManager.default.createDirectory(at: u, withIntermediateDirectories: true)
    return u
}

final class Horloge: @unchecked Sendable {
    private let verrou = NSLock()
    private var t: Date
    init(_ t: Date = Date(timeIntervalSince1970: 1_800_000_000)) { self.t = t }
    var maintenant: Date { verrou.lock(); defer { verrou.unlock() }; return t }
    func avancer(_ s: TimeInterval) { verrou.lock(); t = t.addingTimeInterval(s); verrou.unlock() }
}

final class Journal: @unchecked Sendable {
    private let verrou = NSLock()
    private var lignes: [String] = []
    func noter(_ l: String) { verrou.lock(); lignes.append(l); verrou.unlock() }
    var tout: [String] { verrou.lock(); defer { verrou.unlock() }; return lignes }
}

/// Trousseau qui note ses écritures dans le même journal que le faux serveur.
final class CoffreEspion: Coffre, @unchecked Sendable {
    private let verrou = NSLock()
    private var valeurs: [Entree: String] = [:]
    private var illisible = false
    let journal: Journal
    init(renouvellement: String?, journal: Journal = Journal()) {
        valeurs[.renouvellement] = renouvellement
        self.journal = journal
    }
    func rendreIllisible(_ v: Bool) { verrou.lock(); illisible = v; verrou.unlock() }
    func lire(_ e: Entree) throws -> String? {
        verrou.lock(); defer { verrou.unlock() }
        if illisible { throw NSError(domain: "trousseau", code: -25308) }
        return valeurs[e]
    }
    func ecrire(_ jeton: String?, _ e: Entree) throws {
        verrou.lock(); defer { verrou.unlock() }
        valeurs[e] = jeton
        journal.noter("coffre \(e.rawValue) = \(jeton ?? "nil")")
    }
    func valeur(_ e: Entree) -> String? { verrou.lock(); defer { verrou.unlock() }; return valeurs[e] }
}

/// Un faux serveur : jetons d'accès, renouvellement qui change à chaque usage, coupures à la demande.
final class FauxServeur: Transport, @unchecked Sendable {
    private let verrou = NSLock()
    let journal: Journal
    private var valides: Set<String> = []
    private var renouvellementCourant: String
    /// Le dernier jeton consommé : accepté une seule fois tant que son successeur n'a pas servi (la reprise du serveur).
    private var renouvellementPrecedent: String?
    private var _renouvellements = 0
    private var _requetes = 0
    private var _revocations: [String] = []
    private var _coupe = false
    private var _statutRenouvellement: Int?
    private var _statutRevocation = 200
    private var _statutApi: Int?
    private var _delaiMs = 0
    private var _reponsesAPerdre = 0
    private var _expireDans = 3600
    private var _retenus: Set<String> = []
    private var _arrives: Set<String> = []
    private var _laisserPasser = false

    init(renouvellement: String = "R0", journal: Journal = Journal()) {
        renouvellementCourant = renouvellement
        self.journal = journal
    }

    private func avecVerrou<T>(_ f: () -> T) -> T { verrou.lock(); defer { verrou.unlock() }; return f() }
    var renouvellements: Int { avecVerrou { _renouvellements } }
    var requetes: Int { avecVerrou { _requetes } }
    var revocations: [String] { avecVerrou { _revocations } }
    var coupe: Bool { get { avecVerrou { _coupe } } set { avecVerrou { _coupe = newValue } } }
    var statutRenouvellement: Int? { get { avecVerrou { _statutRenouvellement } } set { avecVerrou { _statutRenouvellement = newValue } } }
    var statutRevocation: Int { get { avecVerrou { _statutRevocation } } set { avecVerrou { _statutRevocation = newValue } } }
    var statutApi: Int? { get { avecVerrou { _statutApi } } set { avecVerrou { _statutApi = newValue } } }
    var delaiMs: Int { get { avecVerrou { _delaiMs } } set { avecVerrou { _delaiMs = newValue } } }
    /// Réponses de renouvellement à perdre : le serveur change le jeton, la réponse n'arrive pas.
    var reponsesAPerdre: Int { get { avecVerrou { _reponsesAPerdre } } set { avecVerrou { _reponsesAPerdre = newValue } } }
    var expireDans: Int { get { avecVerrou { _expireDans } } set { avecVerrou { _expireDans = newValue } } }

    /// Retient la réponse d'un chemin : le serveur a traité la demande, l'app ne le sait pas encore.
    func retenir(_ chemin: String) { avecVerrou { _ = _retenus.insert(chemin) } }
    func liberer(_ chemin: String) { avecVerrou { _ = _retenus.remove(chemin) } }
    /// Les demandes déjà retenues le restent ; les suivantes passent.
    func neRetenirQueLesPremiers() { avecVerrou { _laisserPasser = true } }
    /// Attend qu'une demande soit arrivée sur ce chemin retenu.
    func attendre(_ chemin: String) async throws {
        while !avecVerrou({ _arrives.contains(chemin) }) { try await Task.sleep(nanoseconds: 1_000_000) }
    }

    func invaliderLesAcces() { avecVerrou { valides.removeAll() } }

    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        let delai = delaiMs
        if delai > 0 { try await Task.sleep(nanoseconds: UInt64(delai) * 1_000_000) }
        let (code, corps) = try traiter(r)
        let chemin = r.url?.path ?? ""
        let retenue = avecVerrou { () -> Bool in
            guard _retenus.contains(chemin), !_laisserPasser else { return false }
            _arrives.insert(chemin)
            return true
        }
        if retenue {
            while avecVerrou({ _retenus.contains(chemin) }) { try? await Task.sleep(nanoseconds: 1_000_000) }
            // Le réseau est tombé entre-temps : la réponse se perd.
            if coupe { throw URLError(.networkConnectionLost) }
        }
        return (Data(corps.utf8), HTTPURLResponse(url: r.url!, statusCode: code, httpVersion: nil, headerFields: nil)!)
    }

    private func traiter(_ r: URLRequest) throws -> (Int, String) {
        verrou.lock(); defer { verrou.unlock() }
        _requetes += 1
        if _coupe { throw URLError(.notConnectedToInternet) }
        let chemin = r.url?.path ?? ""
        let json = r.httpBody.flatMap { try? JSONSerialization.jsonObject(with: $0) } as? [String: String] ?? [:]
        switch chemin {
        case "/app/jeton":
            if let s = _statutRenouvellement { return (s, #"{"error":"app coupée"}"#) }
            let presente = json["jeton"]
            let bon = json["sorte"] == "code" ? json["code"] == "bon-code" : (presente == renouvellementCourant || presente == renouvellementPrecedent)
            guard bon else { return (400, #"{"error":"invalid_grant"}"#) }
            if json["sorte"] == "code" || presente == renouvellementCourant { renouvellementPrecedent = renouvellementCourant } else { renouvellementPrecedent = nil }
            _renouvellements += 1
            let acces = "acces-\(_renouvellements)", suivant = "R\(_renouvellements)"
            valides.insert(acces)
            renouvellementCourant = suivant
            if _reponsesAPerdre > 0 {
                _reponsesAPerdre -= 1
                journal.noter("serveur : réponse perdue")
                throw URLError(.networkConnectionLost)
            }
            journal.noter("serveur : \(acces)")
            return (200, #"{"acces":"\#(acces)","renouvellement":"\#(suivant)","expire_dans":\#(_expireDans)}"#)
        case "/app/revoquer":
            _revocations.append(json["jeton"] ?? "?")
            return (_statutRevocation, "{}")
        default:
            let jeton = (r.value(forHTTPHeaderField: "Authorization") ?? "").replacingOccurrences(of: "Bearer ", with: "")
            journal.noter("api \(jeton) \(r.httpMethod ?? "") \(chemin)")
            if let s = _statutApi { return (s, #"{"error":"Ton essai est terminé : ton compte est en lecture seule. Tu peux exporter tes données."}"#) }
            guard valides.contains(jeton) else { return (401, #"{"error":"jeton invalide"}"#) }
            return (200, #"{"n":1}"#)
        }
    }
}

func client(_ serveur: FauxServeur, coffre: CoffreEspion, cache: Cache, horloge: Horloge = Horloge()) -> ClientAPI {
    ClientAPI(base: URL(string: "https://survol.test")!, transport: serveur, coffre: coffre, cache: cache,
              maintenant: { horloge.maintenant })
}

func lireTout<T: Codable & Sendable>(_ flux: AsyncThrowingStream<Lu<T>, Error>) async -> (valeurs: [Lu<T>], erreur: Error?) {
    var valeurs: [Lu<T>] = []
    do { for try await v in flux { valeurs.append(v) } } catch { return (valeurs, error) }
    return (valeurs, nil)
}
