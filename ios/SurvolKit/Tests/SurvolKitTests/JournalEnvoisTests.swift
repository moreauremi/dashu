import Foundation
import Testing
@testable import SurvolKit

@Suite struct JournalEnvoisTests {
    /// iPhone verrouillé : un journal qui ne se lit pas n'est pas un journal vide.
    @Test func unJournalIllisibleNeSEcrasePas() throws {
        let (journal, source, dossier) = try preparer()
        defer { try? FileManager.default.removeItem(at: dossier) }
        let envoi = try journal.ajouter(copiant: source, nom: "a.jpg", espace: "ecole", dossier: nil, compte: 1)
        let fichier = FichiersLocaux(cache: dossier).envois.appendingPathComponent("journal.json")
        // Un dossier à sa place : il existe, et ne se lit pas.
        try FileManager.default.removeItem(at: fichier)
        try FileManager.default.createDirectory(at: fichier, withIntermediateDirectories: false)
        #expect(throws: (any Error).self) { _ = try journal.lister(compte: 1) }
        #expect(throws: (any Error).self) { _ = try journal.ajouter(copiant: source, nom: "b.jpg", espace: "ecole", dossier: nil, compte: 1) }
        journal.noterUpload("u1", pour: envoi)
        #expect(FileManager.default.fileExists(atPath: journal.fichier(de: envoi).path))
        #expect(try FileManager.default.contentsOfDirectory(atPath: fichier.path).isEmpty, "rien d'écrit par-dessus")
    }

    /// Session expirée, puis un autre compte : il ne voit ni n'efface les envois du premier.
    @Test func chaqueCompteNeVoitQueSesEnvois() throws {
        let (journal, source, dossier) = try preparer()
        defer { try? FileManager.default.removeItem(at: dossier) }
        let premier = try journal.ajouter(copiant: source, nom: "a.jpg", espace: "ecole", dossier: nil, compte: 1)
        let second = try journal.ajouter(copiant: source, nom: "b.jpg", espace: "ecole", dossier: nil, compte: 2)
        #expect(try journal.lister(compte: 2) == [second])
        journal.retirer(second)
        #expect(try journal.lister(compte: 1) == [premier])
    }

    /// Les envois en attente de la version 5, sans compte, dans le cache : repris une seule fois, même après une coupure au milieu.
    @Test func laFileDeLaVersion5EstReprise() throws {
        let (journal, _, dossier) = try preparer()
        defer { try? FileManager.default.removeItem(at: dossier) }
        let ancien = FichiersLocaux(cache: dossier.appendingPathComponent("cache", isDirectory: true))
        try FileManager.default.createDirectory(at: ancien.envois, withIntermediateDirectories: true)
        let vieux = ancien.envois.appendingPathComponent("journal.json")
        let json = Data(#"[{"id":"8C1B1C9E-7E0B-4E0A-9E53-0D7E6E0F0A11","nom":"a","taille":1,"local":"l","upload":"u1"}]"#.utf8)
        try json.write(to: vieux)
        try Data("x".utf8).write(to: ancien.envois.appendingPathComponent("l"))

        journal.reprendre(ancien, compte: 1)
        let repris = try journal.lister(compte: 1)
        #expect(repris.map(\.upload) == ["u1"])
        #expect(!FileManager.default.fileExists(atPath: ancien.envois.path))

        // Tuée entre le journal et la copie : l'ancien dossier est encore là, la ligne déjà ici.
        let copie = journal.fichier(de: try #require(repris.first))
        try FileManager.default.createDirectory(at: ancien.envois, withIntermediateDirectories: true)
        try json.write(to: vieux)
        try FileManager.default.moveItem(at: copie, to: ancien.envois.appendingPathComponent("l"))
        journal.reprendre(ancien, compte: 1)
        #expect(try journal.lister(compte: 1) == repris)
    }

    private func preparer() throws -> (JournalEnvois, source: URL, dossier: URL) {
        let dossier = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dossier, withIntermediateDirectories: true)
        let source = dossier.appendingPathComponent("a.jpg")
        try Data("x".utf8).write(to: source)
        return (JournalEnvois(fichiers: FichiersLocaux(cache: dossier)), source, dossier)
    }
}
