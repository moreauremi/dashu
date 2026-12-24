import SurvolKit
import Testing
import UIKit

@testable import Survol

/// Le compte vu de l'app : rien ne part sans Face ID, un mot de passe faux ne déconnecte pas, et une suppression dont la
/// réponse s'est perdue efface quand même l'iPhone.
@MainActor
struct CompteAppTests {
    private let transport = TransportTemoinDuCompte()
    private let dossier = URL.temporaryDirectory.appending(path: UUID().uuidString)
    private var brouillons: Brouillons { Brouillons(dossier: dossier.appending(path: "brouillons")) }

    private func session(menage: Menage? = nil) throws -> Session {
        try brouillons.garder(Brouillon(compte: 1, note: 1, espace: "perso", titre: "T", md: "texte", revision: 1))
        return Session(
            serveur: try #require(URL(string: "https://essai.invalid")), transport: transport,
            coffre: CoffreMemoire(renouvellement: "essai"), cache: Cache(dossier: dossier.appending(path: "cache")), brouillons: brouillons, menage: menage
        )
    }

    private func modele(_ session: Session, _ reponse: VerrouIPhone.Reponse = .oui) async -> ModeleCompte {
        let modele = ModeleCompte(session: session, verrou: { _ in reponse })
        await modele.charger()
        await modele.chargerAppareils()
        return modele
    }

    private func supprimer(_ modele: ModeleCompte, _ motDePasse: String) async -> String? {
        await modele.supprimer(motDePasse: motDePasse) { throw ErreurSurvol.illisible }
    }

    private var brouillonsLa: Bool { FileManager.default.fileExists(atPath: brouillons.dossier.path(percentEncoded: false)) }

    @Test(arguments: [VerrouIPhone.Reponse.non, .sansCode])
    func sansFaceIDRienNePart(_ reponse: VerrouIPhone.Reponse) async throws {
        let session = try session()
        let modele = await modele(session, reponse)
        let autre = try #require(modele.appareils?.last)
        let avant = transport.demandes.count
        #expect(await supprimer(modele, "bon") != nil)
        #expect(await modele.changerMotDePasse(actuel: "bon", nouveau: "douze-signes") != nil)
        #expect(await modele.retirer(autre) != nil)
        #expect(transport.demandes.count == avant)
        #expect(modele.sansCode == (reponse == .sansCode))
        #expect(session.etat == .connectee)
    }

    @Test func unMotDePasseFauxResteConnecte() async throws {
        let session = try session()
        let modele = await modele(session)
        #expect(await supprimer(modele, "faux")?.contains("incorrect") == true)
        #expect(await modele.changerMotDePasse(actuel: "faux", nouveau: "douze-signes")?.contains("incorrect") == true)
        #expect(session.etat == .connectee)
        #expect(brouillonsLa)
        #expect(transport.demandes.filter { $0 == "POST /app/jeton" }.count == 1, "aucun renouvellement de plus")
    }

    @Test func supprimerEffaceLIPhone() async throws {
        let session = try session()
        #expect(await supprimer(await modele(session), "bon") == nil)
        #expect(session.etat == .deconnectee)
        #expect(!brouillonsLa)
    }

    @Test func suppressionFaiteMaisReponsePerdue() async throws {
        let session = try session()
        let modele = await modele(session)
        transport.perdus = ["/compte/suppression"]
        transport.compteDisparu = true
        #expect(await supprimer(modele, "bon") != nil)
        #expect(session.etat == .deconnectee)
        for _ in 0..<200 where brouillonsLa { try await Task.sleep(for: .milliseconds(10)) }
        #expect(!brouillonsLa)
    }

    @Test func suppressionPerdueEnRouteNEffaceRien() async throws {
        let session = try session()
        let modele = await modele(session)
        transport.perdus = ["/compte/suppression"]
        #expect(await supprimer(modele, "bon") != nil)
        #expect(session.etat == .connectee)
        #expect(!session.suppressionEnDoute)
        #expect(brouillonsLa)
    }

    /// Un autre écran apprend la fin de la session avant que la suppression ait rendu la main.
    @Test func unAutreEcranLApprendAvant() async throws {
        let session = try session()
        let modele = await modele(session)
        transport.perdus = ["/compte/suppression"]
        transport.compteDisparu = true
        transport.avantDePerdre = { await session.noter(ErreurSurvol.deconnecte) }
        #expect(await supprimer(modele, "bon") != nil)
        #expect(!brouillonsLa)
        #expect(!session.suppressionEnDoute)
    }

    /// Rien n'était parti : le réseau revenu lève le doute, et une session qui expire plus tard garde les brouillons.
    @Test func leDouteSeLeveAuRetourDuReseau() async throws {
        let session = try session()
        let modele = await modele(session)
        transport.perdus = ["/compte/suppression", "/compte"]
        #expect(await supprimer(modele, "bon") != nil)
        #expect(session.suppressionEnDoute)
        transport.perdus = []
        await session.reveiller()
        #expect(!session.suppressionEnDoute)
        session.noter(ErreurSurvol.deconnecte)
        #expect(session.etat == .deconnectee)
        #expect(brouillonsLa)
    }

    @Test func leDouteSurvitALAppTuee() throws {
        let menage = Menage(coffre: CoffreMemoire(), dossier: dossier.appending(path: "marques"))
        #expect(menage.faire())
        try session(menage: menage).suppressionEnDoute = true
        let relancee = try session(menage: menage)
        #expect(relancee.etat == .connectee)
        #expect(relancee.suppressionEnDoute)
        relancee.suppressionEnDoute = false
        #expect(try !session(menage: menage).suppressionEnDoute)
    }

    /// Le conseil sur le mot de passe remplace la phrase générale qu'un autre écran a déjà posée.
    @Test func lExplicationPasseApresLaPhraseGenerale() throws {
        let session = try session()
        session.noter(ErreurSurvol.deconnecte)
        session.noter(ErreurSurvol.deconnecte, message: "essaie le nouveau")
        #expect(session.message == "essaie le nouveau")
    }

    @Test func ceQuiSeRegle() async throws {
        let modele = await modele(try session())
        #expect(modele.titulaire?.id == 1)
        #expect(modele.titulaire?.a_mot_de_passe == true)
        #expect(await modele.montrer("trouvable", false) == nil)
        #expect(modele.compte?.visibilite.trouvable == false)
        #expect(await modele.choisirNomUtilisateur("lina") == nil)
        #expect(modele.compte?.nom_utilisateur == "lina")
        #expect(modele.compte?.nom_modifiable_le != nil)
        #expect(modele.appareils?.first?.courant == true)
        let autre = try #require(modele.appareils?.last)
        #expect(await modele.retirer(autre) == nil)
        #expect(await modele.retirer(autre) == nil, "déjà déconnecté : c'est ce qu'on voulait")
        #expect(modele.appareils?.contains(autre) == false)
    }

    @Test func laPhotoPartEnPetitCarre() async throws {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let grande = UIGraphicsImageRenderer(size: CGSize(width: 3000, height: 1500), format: format).jpegData(withCompressionQuality: 0.5) { contexte in
            contexte.fill(CGRect(x: 0, y: 0, width: 3000, height: 1500))
        }
        let reduite = try #require(await RenduPhoto.reduire(grande))
        #expect(reduite.size == CGSize(width: 2048, height: 1024))
        let image = try #require(UIImage(data: RenduPhoto.jpeg(reduite, carre: Cadrage(image: reduite.size).carre)))
        #expect(image.size == CGSize(width: 512, height: 512))
        #expect(await RenduPhoto.reduire(Data("pas une image".utf8)) == nil)
    }
}

/// Le serveur d'essai, avec une réponse à perdre et un compte qui peut avoir disparu.
private final class TransportTemoinDuCompte: Transport, @unchecked Sendable {
    private let dedans = TransportEssai()
    private let verrou = NSLock()
    private var _demandes: [String] = []
    var demandes: [String] { verrou.withLock { _demandes } }
    var perdus: Set<String> = []
    /// Ce qui se passe dans l'app pendant que la réponse se perd.
    var avantDePerdre: (@Sendable () async -> Void)?
    /// Après la réponse perdue, le serveur ne connaît plus ce compte.
    var compteDisparu = false
    private var disparu = false

    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        let chemin = (r.url?.path() ?? "").replacing("/api/app/v1", with: "")
        verrou.withLock { _demandes.append("\(r.httpMethod ?? "") \(chemin)") }
        if perdus.contains(chemin) {
            disparu = compteDisparu
            await avantDePerdre?()
            throw URLError(.networkConnectionLost)
        }
        if disparu, let url = r.url {
            let code = chemin == "/app/jeton" ? 400 : 401
            return (Data(#"{"error":"invalid_grant"}"#.utf8), HTTPURLResponse(url: url, statusCode: code, httpVersion: nil, headerFields: nil)!)
        }
        return try await dedans.envoyer(r)
    }
}
