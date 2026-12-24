import Foundation
import Testing
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import SurvolKit

/// Le mode `-essai` des fichiers : les mêmes refus que le serveur, et un envoi complet de bout en bout.
@Suite struct EssaiFichiersTests {
    let maintenant = Horodatage("2027-01-13T09:41:00+01:00")!.date

    func api() -> ClientAPI {
        ClientAPI(base: URL(string: "https://essai.test")!, transport: TransportEssai(maintenant: { maintenant }),
                  coffre: CoffreMemoire(renouvellement: "essai"), cache: Cache(dossier: dossierTemporaire()), maintenant: { maintenant })
    }

    func lire<T: Codable & Sendable>(_ a: ClientAPI, _ chemin: String, _ query: [String: String] = [:], _ type: T.Type) async throws -> T {
        var dernier: T?
        for try await v in a.lire(chemin, query) as AsyncThrowingStream<Lu<T>, Error> { dernier = v.valeur }
        return try #require(dernier)
    }

    @Test func listerUnDossierUnEspaceEtChercher() async throws {
        let a = api()
        let dossier = try await lire(a, "/files", ["space": "ecole", "folder": "2"], [Fichier].self)
        #expect(Set(dossier.map(\.id)) == [1, 2])
        let espace = try await lire(a, "/files", ["space": "ecole"], [Fichier].self)
        #expect(espace.allSatisfy { $0.space == "ecole" } && espace.count >= 3)
        let trouves = try await lire(a, "/files", ["q": "RAPPORT"], [Fichier].self)
        #expect(trouves.map(\.name) == ["Rapport de stage v3.docx"], "casse ignorée")
        let accents = try await lire(a, "/files", ["q": "schema"], [Fichier].self)
        #expect(accents.map(\.id) == [2], "accents ignorés")
    }

    @Test func unFichierMarkdownDevientUneNoteEtPartDansLaCorbeille() async throws {
        let a = api()
        let envoi: EnvoiOuvert = try await a.ecrire(.post, "/files/uploads", NouvelEnvoi(name: "Cours.md", size: 3, space: "ecole"))
        let (code, octets) = try await a.envoyerOctets(.put, "/files/uploads/\(envoi.upload)", ["offset": "0"], Data("abc".utf8), type: "application/octet-stream")
        #expect(code == 201)
        let fichier = try JSONDecoder().decode(Fichier.self, from: octets)
        #expect(fichier.estMarkdown)
        let fait = try await a.enNote(fichier: fichier.id)
        #expect(fait.note.title == "Cours")
        #expect(fait.note.space == "ecole")
        let corbeille = try await lire(a, "/trash", [:], [ElementCorbeille].self)
        #expect(corbeille.map(\.cle) == ["fichier-\(fichier.id)"])
        await #expect(throws: ErreurSurvol.refus(code: 400, message: "Seul un fichier Markdown (.md) peut devenir une note.")) {
            _ = try await a.enNote(fichier: 3)
        }
    }

    @Test func annulerUneSuppressionRendLeDossierEtSonContenu() async throws {
        let a = api()
        let avant = try await lire(a, "/files", ["space": "ecole", "folder": "2"], [Fichier].self)
        try await a.supprimer("/folders/2")
        #expect(try await lire(a, "/folders", [:], [Dossier].self).contains { $0.id == 2 } == false)
        let _: Vide = try await a.ecrire(.post, "/trash/dossier/2/restore", Vide())
        #expect(try await lire(a, "/folders", [:], [Dossier].self).contains { $0.id == 2 })
        let apres = try await lire(a, "/files", ["space": "ecole", "folder": "2"], [Fichier].self)
        #expect(Set(apres.map(\.id)) == Set(avant.map(\.id)))
    }

    @Test func renommerDeplacerSupprimer() async throws {
        let a = api()
        let renomme: Fichier = try await a.ecrire(.patch, "/files/3", ModifFichier(name: "Rapport final"))
        #expect(renomme.name == "Rapport final.docx", "l'extension ne change jamais")
        let deplace: Fichier = try await a.ecrire(.patch, "/files/3", ModifFichier(folder: .valeur(2)))
        #expect(deplace.folder == 2 && deplace.space == "ecole")
        let racine: Fichier = try await a.ecrire(.patch, "/files/3", ModifFichier(folder: .nul))
        #expect(racine.folder == nil)
        await #expect(throws: ErreurSurvol.refus(code: 400, message: "name ne peut pas être vide")) {
            let _: Fichier = try await a.ecrire(.patch, "/files/3", ModifFichier(name: ".docx"))
        }
        try await a.supprimer("/files/3")
        #expect(try await lire(a, "/files", [:], [Fichier].self).contains { $0.id == 3 } == false)
        await #expect(throws: ErreurSurvol.refus(code: 404, message: "fichier introuvable")) { try await a.supprimer("/files/3") }
    }

    @Test func lesDossiersSuiventLesRegles() async throws {
        let a = api()
        let nouveau: Dossier = try await a.ecrire(.post, "/folders", NouveauDossier(name: "  TP  1 ", parent: 2))
        #expect(nouveau.name == "TP 1" && nouveau.space == "ecole" && nouveau.parent == 2)
        await #expect(throws: ErreurSurvol.refus(code: 400, message: "Un dossier « tp 1 » existe déjà ici.")) {
            let _: Dossier = try await a.ecrire(.post, "/folders", NouveauDossier(name: "tp 1", parent: 2))
        }
        await #expect(throws: ErreurSurvol.refus(code: 400, message: "Donne un nom au dossier.")) {
            let _: Dossier = try await a.ecrire(.post, "/folders", NouveauDossier(name: "  ", space: "perso"))
        }
        // Un dossier dans lui-même : refusé.
        await #expect(throws: ErreurSurvol.self) {
            let _: Dossier = try await a.ecrire(.patch, "/folders/1", ModifDossier(parent: .valeur(2)))
        }
        let deplace: Dossier = try await a.ecrire(.patch, "/folders/3", ModifDossier(parent: .nul))
        #expect(deplace.parent == nil)
        try await a.supprimer("/folders/1")
        let restants = try await lire(a, "/folders", [:], [Dossier].self)
        #expect(!restants.contains { $0.id == 1 || $0.id == 2 } && restants.contains { $0.id == 3 }, "un dossier emporte ses sous-dossiers")
        let fichiers = try await lire(a, "/files", [:], [Fichier].self)
        #expect(!fichiers.contains { $0.folder == 2 }, "et ses fichiers")
    }

    @Test func unEnvoiCompletEnMorceaux() async throws {
        let a = api()
        let contenu = Data(repeating: 7, count: 25)
        let envoi = EnvoiEnAttente(nom: "../Photo 1.jpg", taille: 25, espace: "ecole", dossier: 2, local: "x")
        let f = try await Televerseur(serveur: a, morceau: 10, attentes: [])
            .envoyer(envoi, depuis: fichierDe(contenu), ouvert: { _ in }, progression: { _ in })
        #expect(f.size == 25 && f.folder == 2 && f.space == "ecole" && f.mime == "image/jpeg")
        #expect(try await lire(a, "/files", ["folder": "2"], [Fichier].self).contains { $0.id == f.id })
        let stockage = try await lire(a, "/files/stockage", [:], Stockage.self)
        #expect(stockage.used >= 25 && stockage.cap == stockage.max_upload && stockage.refus(pour: 1) == nil)
    }

    @Test func unEnvoiTropGrosEstRefuseAvecLeMessageDuServeur() async throws {
        let a = api()
        await #expect(throws: ErreurSurvol.refus(code: 413, message: "Fichier trop volumineux : 2 Go au plus.")) {
            _ = try await a.ouvrirEnvoi(NouvelEnvoi(name: "énorme.bin", size: 3 * 1024 * 1024 * 1024, folder: 2))
        }
    }

    @Test func unEnvoiCoupeEstRepris() async throws {
        let a = api()
        let ouvert = try await a.ouvrirEnvoi(NouvelEnvoi(name: "gros.bin", size: 30, folder: 2))
        _ = try await a.envoyerMorceau(ouvert.upload, offset: 0, octets: Data(repeating: 1, count: 12))
        // L'app est tuée ici ; au lancement, elle reprend avec l'identifiant gardé au journal.
        let envoi = EnvoiEnAttente(nom: "gros.bin", taille: 30, espace: "ecole", dossier: 2, local: "x", upload: ouvert.upload)
        let source = try fichierDe(Data(repeating: 1, count: 30))
        let f = try await Televerseur(serveur: a, morceau: 10, attentes: [])
            .envoyer(envoi, depuis: source, ouvert: { _ in }, progression: { _ in })
        #expect(f.size == 30)
        #expect(try await lire(a, "/files", ["folder": "2", "q": "gros"], [Fichier].self).count == 1, "un seul fichier, pas deux")
    }
}
