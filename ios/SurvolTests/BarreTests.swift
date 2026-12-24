import Testing

@testable import Survol

struct BarreTests {
    @Test func parDefautQuatreOngletsPuisPlus() {
        let barre = Barre()
        #expect(barre.onglets == [.accueil, .taches, .notes, .agenda, .plus])
        #expect(barre.selection == .accueil)
    }

    @Test func plusResteToujoursLeDernierEtUnique() {
        let barre = Barre(cles: ["files", "notes", "settings", "new-note", "search"])
        #expect(barre.onglets == [.fichiers, .notes, .plus])
    }

    @Test func quatreAuPlusEtSansDoublon() {
        let barre = Barre(cles: ["tasks", "tasks", "notes", "files", "calendar", "dashboard"])
        #expect(barre.onglets == [.taches, .notes, .fichiers, .agenda, .plus])
    }

    @Test func uneListeSansOngletConnuRevientAuxOngletsParDefaut() {
        #expect(Barre(cles: []).onglets == Barre().onglets)
        #expect(Barre(cles: ["search", "inconnu"]).onglets == Barre().onglets)
    }

    @Test func ongletChoisiQuiDisparaitLaSelectionSuit() {
        var barre = Barre(cles: ["tasks", "notes", "calendar"], selection: .notes)
        barre.remplacer(cles: ["tasks", "calendar"])
        #expect(barre.onglets.contains(barre.selection))
        #expect(barre.selection == .taches)
    }

    @Test func ongletChoisiQuiResteNeBougePas() {
        var barre = Barre(cles: ["tasks", "notes", "calendar"], selection: .agenda)
        barre.remplacer(cles: ["calendar", "files"])
        #expect(barre.selection == .agenda)
    }

    @Test func plusPeutEtreChoisiEtResteLa() {
        var barre = Barre(selection: .plus)
        #expect(barre.selection == .plus)
        barre.remplacer(cles: ["notes"])
        #expect(barre.selection == .plus)
    }

    @Test func toutesLesCombinaisonsGardentUneSelectionValide() {
        let cles = ["dashboard", "tasks", "notes", "files", "calendar", "revisions", "minuteur", "tableaux"]
        for masque in 0..<(1 << cles.count) {
            let choisies = cles.indices.filter { masque & (1 << $0) != 0 }.map { cles[$0] }
            for depart in Onglet.allCases {
                var barre = Barre(selection: depart)
                barre.remplacer(cles: choisies)
                #expect(barre.onglets.contains(barre.selection))
            }
        }
    }
}
