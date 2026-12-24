import Foundation
import Testing
@testable import SurvolKit

@Suite struct PhotosDeNoteTests {
    @Test func seulesLesImagesDuCompteSeChargent() {
        #expect(ImageDeNote("/files/12/raw")?.fichier == 12)
        #expect(ImageDeNote("/files/12/raw") != nil && ImageDeNote("/files/12/raw")?.rapport == nil)
        #expect(ImageDeNote("/files/12/raw#1600x1200")?.rapport == 1600.0 / 1200.0)
        for refusee in [
            "https://pirate.example/files/12/raw", "//pirate.example/files/12/raw", "/files/raw", "/files//raw", "/files/12/raw/",
            "/files/12/raw?x=1", "/files/1/../2/raw", "/files/-1/raw", "/files/0/raw", "/files/12/download", "/files/12/raw#",
            "/files/12/raw#axb", "/files/1234567890123456/raw", "/files/٣/raw",
        ] { #expect(ImageDeNote(refusee) == nil, "\(refusee)") }
    }

    @Test func uneTailleTruqueeNeReservePasDePlace() {
        #expect(ImageDeNote("/files/1/raw#30000x30000") == ImageDeNote("/files/1/raw"))
        #expect(ImageDeNote("/files/1/raw#10x9000") == ImageDeNote("/files/1/raw"))
        #expect(ImageDeNote("/files/1/raw#0x10") == nil)
    }

    @Test func unNumeroNEnContientPasUnAutre() {
        #expect(ImageDeNote.dans("a ![x](/files/12/raw#4x3)", fichier: 12))
        #expect(!ImageDeNote.dans("a ![x](/files/112/raw)", fichier: 12))
        #expect(!ImageDeNote.dans("a ![x](/files/12/raw)", fichier: 1))
    }

    /// Arrivée au serveur, la photo reste au journal sans sa copie, jusqu'à ce que la note l'ait.
    @Test func unePhotoArriveeAttendSaNote() throws {
        let dossier = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dossier, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dossier) }
        let source = dossier.appendingPathComponent("a.jpg")
        try Data("x".utf8).write(to: source)
        let journal = JournalEnvois(fichiers: FichiersLocaux(cache: dossier))
        let place = PlaceDansNote(note: 7, largeur: 4, hauteur: 3)
        let envoi = try journal.ajouter(copiant: source, nom: "a.jpg", espace: "ecole", dossier: nil, compte: 1, place: place)

        journal.noterFichier(12, pour: envoi)
        #expect(!FileManager.default.fileExists(atPath: journal.fichier(de: envoi).path))
        #expect(try journal.lister(compte: 1).map(\.fichier) == [12])
        #expect(try journal.lister(compte: 1).first?.place == place)
        journal.retirer(envoi)
        #expect(try journal.lister(compte: 1).isEmpty)
    }

    /// Le journal d'une version précédente de l'app se lit encore.
    @Test func unAncienJournalSeLit() throws {
        let json = #"{"id":"8C1B1C9E-7E0B-4E0A-9E53-0D7E6E0F0A11","nom":"a","taille":1,"local":"l"}"#
        let envoi = try JSONDecoder().decode(EnvoiEnAttente.self, from: Data(json.utf8))
        #expect(envoi.place == nil)
        #expect(envoi.fichier == nil)
    }
}
