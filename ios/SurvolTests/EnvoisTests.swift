import Foundation
import SurvolKit
import Testing

@testable import Survol

/// La file partagée par Fichiers et les notes : ni perte, ni double, ni mélange de comptes.
@MainActor
struct EnvoisTests {
    private let dossier = URL.temporaryDirectory.appending(path: UUID().uuidString)
    private let lieu = Lieu(espace: "ecole", dossier: nil)
    private let place = PlaceDansNote(note: 7, largeur: 4, hauteur: 3)

    private func file(_ transport: any Transport) throws -> EnvoisEnCours {
        let session = Session(
            serveur: try #require(URL(string: "https://essai.invalid")), transport: transport, coffre: CoffreMemoire(renouvellement: "essai"),
            cache: Cache(dossier: dossier.appending(path: "cache")), essai: true
        )
        return EnvoisEnCours(session: session, dossier: dossier.appending(path: "brouillons"))
    }

    private func photo() throws -> SourceEnvoi {
        try FileManager.default.createDirectory(at: dossier, withIntermediateDirectories: true)
        let url = dossier.appending(path: "\(UUID().uuidString).jpg")
        try Data("photo".utf8).write(to: url)
        return SourceEnvoi(url: url, nom: "photo.jpg")
    }

    private func attendre(_ condition: () -> Bool) async throws {
        for _ in 0..<500 where !condition() { try await Task.sleep(for: .milliseconds(10)) }
        #expect(condition())
    }

    @Test func uneSessionFinieGardeLesEnvoisDeSonCompte() throws {
        let envois = try file(Refuse(code: nil))
        envois.ajouter([try photo()], dans: lieu, stockage: nil)
        #expect(envois.transferts.isEmpty, "compte inconnu : rien n'entre")
        envois.ouvrir(compte: 1)
        envois.ajouter([try photo()], dans: lieu, stockage: nil)
        #expect(envois.transferts.count == 1)
        #expect(envois.resteUnFichier, "« Se déconnecter » prévient")
        envois.oublier()
        #expect(envois.transferts.isEmpty)
        envois.ouvrir(compte: 2)
        #expect(envois.transferts.isEmpty, "un autre compte ne les voit pas")
        envois.ouvrir(compte: 1)
        #expect(envois.transferts.count == 1)
    }

    /// Le refus peut être passager : la copie reste jusqu'à « Fermer », et « Réessayer » la renvoie.
    @Test func unRefusGardeLaCopie() async throws {
        let envois = try file(Refuse(code: 400))
        envois.ouvrir(compte: 1)
        envois.ajouter([try photo(), try photo()], dans: lieu, stockage: nil)
        try await attendre { envois.transferts.allSatisfy { if case .echec = $0.etat { true } else { false } } }
        envois.fermer(try #require(envois.transferts.first))
        let reste = try #require(envois.transferts.first)
        let apres = try file(TransportEssai())
        apres.ouvrir(compte: 1)
        #expect(apres.transferts.map(\.id) == [reste.id], "fermé : oublié ; refusé : gardé")
        try await attendre { apres.transferts.allSatisfy { $0.etat == .termine } }
    }

    /// SwiftUI crée des modèles qu'il jette aussitôt : celui de l'écran apprend quand même l'arrivée.
    @Test func leModeleDeLEcranApprendLesArrivees() async throws {
        let session = Session(
            serveur: try #require(URL(string: "https://essai.invalid")), transport: TransportEssai(), coffre: CoffreMemoire(renouvellement: "essai"),
            cache: Cache(dossier: dossier.appending(path: "cache")), essai: true
        )
        let ecran = ModeleFichiers(session: session)
        ecran.ecouterLesEnvois()
        await ecran.charger(lieu)
        let avant = ecran.fichiers(de: lieu, tri: .nom).count
        _ = ModeleFichiers(session: session)
        session.envois.ouvrir(compte: 1)
        session.envois.ajouter([try photo()], dans: lieu, stockage: nil)
        try await attendre { ecran.fichiers(de: lieu, tri: .nom).count == avant + 1 }
    }

    @Test func unePhotoArriveeAttendSaNoteUneSeuleFois() async throws {
        let envois = try file(TransportEssai())
        var recus: [Fichier] = []
        envois.termine = { recus.append($0) }
        envois.ouvrir(compte: 1)
        envois.ajouter([try photo()], dans: lieu, stockage: nil, place: place)
        try await attendre { !recus.isEmpty }
        let fichier = try #require(recus.first)
        #expect(envois.photos(de: 7).map(\.etat) == [.arrivee(fichier.id)])
        // L'app est tuée : la photo attend toujours, et ne repart pas.
        let apres = try file(Refuse(code: nil))
        apres.ouvrir(compte: 1)
        #expect(apres.transferts.isEmpty)
        apres.posee(try #require(apres.photos(de: 7).first).cle)
        #expect(apres.photos(de: 7).isEmpty)
    }

    @Test func lEchecDUnePhotoSeRegleDansSaNote() async throws {
        let envois = try file(Refuse(code: 400))
        envois.ouvrir(compte: 1)
        let envoi = try #require(envois.ajouter([try photo()], dans: lieu, stockage: nil, place: place).first)
        try await attendre { envois.photos(de: 7).allSatisfy { if case .echec = $0.etat { true } else { false } } }
        #expect(envois.montres.isEmpty, "Fichiers ne propose pas de la fermer")
        envois.reessayer(envoi.id)
        #expect(envois.photos(de: 7).map(\.etat) == [.enRoute])
    }

    /// Le serveur répond, mais seulement une fois la photo retirée.
    @Test func unePhotoRetireePendantLaDerniereReponseNeRevientPas() async throws {
        let porte = Barriere()
        let envois = try file(Retenu(porte: porte))
        var recus = 0
        envois.termine = { _ in recus += 1 }
        envois.ouvrir(compte: 1)
        let envoi = try #require(envois.ajouter([try photo()], dans: lieu, stockage: nil, place: place).first)
        for _ in 0..<500 { if await porte.atteinte { break }; try await Task.sleep(for: .milliseconds(10)) }
        envois.retirer(envoi.id)
        await porte.ouvrir()
        try await Task.sleep(for: .milliseconds(200))
        #expect(envois.photos(de: 7).isEmpty)
        #expect(recus <= 1)
        let apres = try file(Refuse(code: nil))
        apres.ouvrir(compte: 1)
        #expect(apres.photos(de: 7).isEmpty)
    }

    /// Dernière réponse perdue, serveur sans mémoire : ni l'app ni son prochain lancement ne renvoient ; « Réessayer », si.
    @Test func unFichierPeutEtreArriveNeRepartQueSurDemande() async throws {
        let compteur = Compteur()
        let transport = FinPerdue(compteur: compteur)
        let envois = try file(transport)
        envois.ouvrir(compte: 1)
        envois.ajouter([try photo()], dans: lieu, stockage: nil)
        try await attendre { envois.transferts.first?.douteux == true }
        let apres = try file(transport)
        apres.ouvrir(compte: 1)
        try await attendre { apres.transferts.first?.douteux == true }
        #expect(await compteur.ouvertures == 1)
        apres.reprendre(try #require(apres.transferts.first))
        try await attendre { apres.transferts.allSatisfy { $0.etat == .termine } }
        #expect(await compteur.ouvertures == 2)
    }
}

private actor Compteur {
    private(set) var ouvertures = 0
    private var perdue = false

    func ouvrir() { ouvertures += 1 }

    /// Vrai la première fois.
    func perdre() -> Bool {
        defer { perdue = true }
        return !perdue
    }
}

/// Le serveur reçoit tout, mais sa première réponse à un morceau se perd.
private struct FinPerdue: Transport {
    let compteur: Compteur
    let essai = TransportEssai()

    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        let reponse = try await essai.envoyer(r)
        if r.httpMethod == "POST", r.url?.path().hasSuffix("/files/uploads") == true { await compteur.ouvrir() }
        if r.httpMethod == "PUT", await compteur.perdre() { throw URLError(.networkConnectionLost) }
        return reponse
    }
}

/// Retient la réponse au dernier morceau, et la rend même à une demande annulée.
private actor Barriere {
    private(set) var atteinte = false
    private var ouverte = false
    private var attente: CheckedContinuation<Void, Never>?

    func passer() async {
        atteinte = true
        if !ouverte { await withCheckedContinuation { attente = $0 } }
    }

    func ouvrir() {
        ouverte = true
        attente?.resume()
        attente = nil
    }
}

private struct Retenu: Transport {
    let porte: Barriere
    let essai = TransportEssai()

    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        let reponse = try await essai.envoyer(r)
        if r.httpMethod == "PUT" { await porte.passer() }
        return reponse
    }
}

/// Donne un jeton, puis refuse tout avec ce code ; `nil` : pas de réseau.
private struct Refuse: Transport {
    let code: Int?

    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        guard let code, let url = r.url else { throw URLError(.notConnectedToInternet) }
        let jeton = url.path() == "/app/jeton"
        let corps = jeton ? #"{"acces":"a","renouvellement":"r","expire_dans":3600}"# : #"{"error":"refusé"}"#
        guard let reponse = HTTPURLResponse(url: url, statusCode: jeton ? 200 : code, httpVersion: nil, headerFields: nil) else { throw URLError(.badURL) }
        return (Data(corps.utf8), reponse)
    }
}
