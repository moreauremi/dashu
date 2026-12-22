import Foundation
import SurvolKit
import Testing

@testable import Survol

/// La file des envois : ni perte, ni double, ni mélange de comptes.
@MainActor
struct EnvoisTests {
    private let dossier = URL.temporaryDirectory.appending(path: UUID().uuidString)
    private let lieu = Lieu(espace: "ecole", dossier: nil)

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
