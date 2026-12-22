import Foundation
import Testing
@testable import SurvolKit

@Suite struct NotesLibresTests {
    // MARK: Le texte tapé

    @Test func unRetourALaLigneSeVoit() {
        #expect(TexteLibre.markdown("un\ndeux\n\ntrois") == "un\n\ndeux\n\ntrois")
        #expect(TexteLibre.markdown("  \n texte \n\n") == "texte")
    }

    @Test func uneListeResteSerree() {
        #expect(TexteLibre.markdown("Courses\n- lait\n- pain\nVoilà") == "Courses\n\n- lait\n- pain\n\nVoilà")
        #expect(TexteLibre.markdown("1. a\n2. b") == "1. a\n2. b")
        #expect(TexteLibre.markdown("2027 commence\n-5 degrés") == "2027 commence\n\n-5 degrés", "ni une liste, ni une marque")
    }

    @Test func leCodeNeBougePas() {
        #expect(TexteLibre.markdown("```\nif a < b\n    c\n```\nfin") == "```\nif a < b\n    c\n```\n\nfin")
    }

    @Test func rienNeDevientInvisible() {
        #expect(TexteLibre.markdown("si a <b> alors") == "si a \\<b> alors")
        #expect(TexteLibre.markdown("    décalé") == "décalé", "quatre espaces feraient du code")
    }

    @Test func sansRienIlNYAPasDeNote() {
        #expect(TexteLibre.note(titre: " \n", corps: "\n  ") == nil)
        #expect(TexteLibre.note(titre: " Cours ", corps: "")?.titre == "Cours")
        #expect(TexteLibre.note(titre: "", corps: "texte")?.md == "texte")
    }

    @Test func unTitreTropLongResteEntierDansLeTexte() throws {
        let long = String(repeating: "é", count: 250)
        let note = try #require(TexteLibre.note(titre: long, corps: "suite"))
        #expect(note.titre.unicodeScalars.count == TexteLibre.titreMax)
        #expect(note.md == long + "\n\nsuite")
    }

    // MARK: Les périodes

    @Test func lesNotesSeRangentParPeriode() throws {
        func note(_ id: Int, _ jour: String) throws -> ResumeNote {
            ResumeNote(id: id, title: "", space: "perso", pinned: false, tags: [], excerpt: "", updated_at: try #require(Horodatage("\(jour)T10:00:00+01:00")))
        }
        let aujourdhui = try #require(Jour("2027-01-13"))
        let notes = [
            try note(1, "2027-01-06"), try note(2, "2027-01-13"), try note(3, "2027-01-12"), try note(4, "2027-01-05"),
            try note(5, "2026-12-13"), try note(6, "2026-11-02"), try note(7, "2027-01-14"),
        ]
        let groupes = PeriodeNote.ranger(notes, aujourdhui: aujourdhui)
        #expect(groupes.map(\.periode) == [
            .aujourdhui, .hier, .septJours, .trenteJours, .mois(annee: 2026, mois: 12), .mois(annee: 2026, mois: 11),
        ])
        #expect(groupes.map { $0.notes.map(\.id) } == [[7, 2], [3], [1], [4], [5], [6]])
    }
}
