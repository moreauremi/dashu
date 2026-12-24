import Foundation
import Security
import SurvolKit
import Testing

@testable import Survol

struct ConnexionTests {
    /// Exigence 7 : sur cet iPhone seulement, jamais synchronisé.
    @Test func attributsDuTrousseau() {
        let acces = Trousseau.valeurs("x")[kSecAttrAccessible] as? String
        #expect(acces == kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly as String)
        #expect(Trousseau.element(.renouvellement)[kSecAttrSynchronizable] as? Bool == false)
    }

    /// Trousseau fermé (iPhone redémarré) : ni connecté, ni déconnecté ; la vraie réponse au déverrouillage.
    @MainActor @Test(arguments: [("jeton" as String?, Session.Etat.connectee), (nil, .deconnectee)])
    func trousseauIllisiblePuisOuvert(jeton: String?, attendu: Session.Etat) throws {
        let coffre = CoffreFerme(jeton: jeton)
        let dossier = URL.temporaryDirectory.appending(path: UUID().uuidString)
        let session = Session(
            serveur: try #require(URL(string: "https://essai.invalid")),
            transport: TransportEssai(), coffre: coffre, cache: Cache(dossier: dossier)
        )
        #expect(session.etat == .illisible)
        session.relire()
        #expect(session.etat == .illisible)
        coffre.ferme = false
        session.relire()
        #expect(session.etat == attendu)
    }
}

/// Se déconnecter efface tout de l'iPhone ; une session expirée garde le texte écrit.
@MainActor
struct DeconnexionTests {
    let dossier = URL.temporaryDirectory.appending(path: UUID().uuidString)
    var brouillons: Brouillons { Brouillons(dossier: dossier.appending(path: "brouillons")) }

    private func session(_ coffre: any Coffre, cache: Cache? = nil) throws -> Session {
        try brouillons.garder(Brouillon(compte: 1, note: 1, espace: "perso", titre: "T", md: "texte", revision: 1))
        return Session(
            serveur: try #require(URL(string: "https://essai.invalid")), transport: TransportEssai(), coffre: coffre,
            cache: cache ?? Cache(dossier: dossier.appending(path: "cache")), brouillons: brouillons,
            menage: Menage(coffre: coffre, dossier: dossier.appending(path: "marques"))
        )
    }

    private func existe(_ url: URL) -> Bool { FileManager.default.fileExists(atPath: url.path(percentEncoded: false)) }

    /// Une app déjà installée, et connectée.
    private func dejaInstallee(_ coffre: any Coffre) throws {
        #expect(Menage(coffre: coffre, dossier: dossier.appending(path: "marques")).faire())
        try coffre.ecrire("jeton", .renouvellement)
    }

    @Test func seDeconnecterEffaceLesBrouillons() async throws {
        let coffre = CoffreMemoire()
        try dejaInstallee(coffre)
        let session = try session(coffre)
        #expect(session.etat == .connectee)
        await session.seDeconnecter()
        #expect(!existe(brouillons.dossier))
        #expect(!existe(Partage.dossier))
        #expect(try coffre.lire(.renouvellement) == nil)
    }

    @Test func uneSessionExpireeGardeLesBrouillons() throws {
        let coffre = CoffreMemoire()
        try dejaInstallee(coffre)
        let session = try session(coffre)
        session.noter(ErreurSurvol.deconnecte)
        #expect(session.etat == .deconnectee)
        #expect(existe(brouillons.dossier))
    }

    /// Une réinstallation ne reprend pas l'ancienne session, et son jeton n'est pas oublié : il sera révoqué.
    @Test func reinstallerRevoqueLAncienJeton() throws {
        let coffre = CoffreMemoire(renouvellement: "ancien")
        #expect(try session(coffre).etat == .deconnectee)
        #expect(try coffre.lire(.aRevoquer) == "ancien")
    }

    /// Le trousseau refuse d'effacer : au lancement suivant, l'ancien jeton ne sert pas, et l'effacement se refait.
    @Test func effacementRefuseSeRefaitAuLancement() async throws {
        let coffre = CoffreTetu()
        try dejaInstallee(coffre)
        let premiere = try session(coffre)
        #expect(premiere.etat == .connectee)
        coffre.refuse = true
        await premiere.seDeconnecter()
        #expect(try coffre.lire(.renouvellement) == "jeton")
        #expect(try session(coffre).etat == .illisible, "toujours refusé : surtout pas connecté")
        coffre.refuse = false
        #expect(try session(coffre).etat == .deconnectee)
        #expect(try coffre.lire(.renouvellement) == nil)
    }

    /// Premier lancement iPhone verrouillé, puis connexion : le lancement suivant ne la défait pas.
    @Test func premierLancementVerrouillePuisConnexion() throws {
        let coffre = CoffreFerme(jeton: nil)
        let menage = Menage(coffre: coffre, dossier: dossier.appending(path: "marques"))
        #expect(!menage.faire(), "trousseau fermé : rien n'est marqué")
        menage.connexionReussie()
        let ouvert = CoffreMemoire(renouvellement: "neuf")
        #expect(Menage(coffre: ouvert, dossier: dossier.appending(path: "marques")).faire())
        #expect(try ouvert.lire(.renouvellement) == "neuf")
    }

    /// Après un renouvellement manqué, le retour du réseau ou de l'app lève la pause tout de suite.
    @Test func leReveilRelanceLeRenouvellement() async throws {
        let coffre = CoffreMemoire()
        try dejaInstallee(coffre)
        let transport = TransportCoupable()
        let session = Session(
            serveur: try #require(URL(string: "https://essai.invalid")), transport: transport, coffre: coffre,
            cache: Cache(dossier: dossier.appending(path: "cache")), brouillons: brouillons
        )
        func lire() async throws { for try await _ in session.client.lire("/tasks", [:]) as AsyncThrowingStream<Lu<[Tache]>, Error> {} }
        transport.coupe = true
        await #expect(throws: ErreurSurvol.horsLigne) { try await lire() }
        transport.coupe = false
        await #expect(throws: ErreurSurvol.horsLigne) { try await lire() }
        await session.reveiller()
        try await lire()
        #expect(session.etat == .connectee)
    }

    @Test func leReveilEffaceLesCopiesTropVieilles() async throws {
        let cache = Cache(dossier: dossier.appending(path: "vieux"))
        try cache.ecrire(Data("{}".utf8), cle: "/tasks", date: Date())
        cache.noterContact(Date(timeIntervalSinceNow: -31 * 86_400))
        await (try session(CoffreMemoire(), cache: cache)).reveiller()
        #expect(cache.lire(cle: "/tasks") == nil)
    }
}

final class TransportCoupable: Transport, @unchecked Sendable {
    private let dedans = TransportEssai()
    var coupe = false
    /// « PATCH /events/3 » : la demande attend, avant d'arriver au serveur.
    var retenue: String?
    /// La prochaine demande de ce nom arrive, sa réponse se perd.
    var perdue: String?
    private let verrou = NSLock()
    private var demandes: [String] = []
    var journal: [String] { verrou.withLock { demandes } }

    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        let nom = "\(r.httpMethod ?? "GET") \((r.url?.path() ?? "").replacing("/api/app/v1", with: ""))"
        verrou.withLock { demandes.append(nom) }
        while retenue == nom { try await Task.sleep(for: .milliseconds(1)) }
        if coupe { throw URLError(.notConnectedToInternet) }
        let reponse = try await dedans.envoyer(r)
        if perdue == nom {
            perdue = nil
            throw URLError(.networkConnectionLost)
        }
        return reponse
    }
}

/// Un trousseau qui refuse d'écrire et d'effacer à la demande.
private final class CoffreTetu: Coffre, @unchecked Sendable {
    private let dedans = CoffreMemoire()
    var refuse = false
    func lire(_ e: Entree) throws -> String? { try dedans.lire(e) }
    func ecrire(_ jeton: String?, _ e: Entree) throws {
        if refuse { throw Trousseau.Erreur(code: errSecInteractionNotAllowed) }
        try dedans.ecrire(jeton, e)
    }
}

private final class CoffreFerme: Coffre, @unchecked Sendable {
    var ferme = true
    let jeton: String?

    init(jeton: String?) { self.jeton = jeton }

    func lire(_ e: Entree) throws -> String? {
        if ferme { throw Trousseau.Erreur(code: errSecInteractionNotAllowed) }
        return e == .renouvellement ? jeton : nil
    }

    func ecrire(_ jeton: String?, _ e: Entree) throws {}
}
