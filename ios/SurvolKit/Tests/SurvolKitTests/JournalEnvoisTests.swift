import Foundation
import Testing
@testable import SurvolKit

@Suite struct JournalEnvoisTests {
    /// iPhone verrouillé : un journal qui ne se lit pas n'est pas un journal vide.
    @Test func unJournalIllisibleNeSEcrasePas() throws {
        let (journal, source, dossier) = try preparer()
        defer { try? FileManager.default.removeItem(at: dossier) }
        let envoi = try journal.ajouter(copiant: source, nom: "a.jpg", espace: "ecole", dossier: nil)
        let fichier = FichiersLocaux(cache: dossier).envois.appendingPathComponent("journal.json")
        // Un dossier à sa place : il existe, et ne se lit pas.
        try FileManager.default.removeItem(at: fichier)
        try FileManager.default.createDirectory(at: fichier, withIntermediateDirectories: false)
        #expect(throws: (any Error).self) { _ = try journal.lister() }
        #expect(throws: (any Error).self) { _ = try journal.ajouter(copiant: source, nom: "b.jpg", espace: "ecole", dossier: nil) }
        journal.noterUpload("u1", pour: envoi)
        #expect(FileManager.default.fileExists(atPath: journal.fichier(de: envoi).path))
        #expect(try FileManager.default.contentsOfDirectory(atPath: fichier.path).isEmpty, "rien d'écrit par-dessus")
    }

    private func preparer() throws -> (JournalEnvois, source: URL, dossier: URL) {
        let dossier = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dossier, withIntermediateDirectories: true)
        let source = dossier.appendingPathComponent("a.jpg")
        try Data("x".utf8).write(to: source)
        return (JournalEnvois(fichiers: FichiersLocaux(cache: dossier)), source, dossier)
    }
}
