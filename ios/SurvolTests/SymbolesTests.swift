import SurvolKit
import Testing
import UIKit

@testable import Survol

/// Un nom de symbole faux ne casse pas la compilation : il affiche du vide.
@MainActor
struct SymbolesTests {
    @Test func iconesDesEspacesEtDesOnglets() {
        #expect(PastilleEspace.symboles.count == 12, "les 12 clés de src/spaces/mod.rs")
        for nom in Array(PastilleEspace.symboles.values) + Onglet.allCases.map(\.symbole) + EcranModules.facultatifs.map(\.symbole)
            + Array(MenuBlocs.Choix.symboles.values) + EtapeCandidature.allCases.map(\.symbole) + ["briefcase", "paperclip", "square.stack", "circle.lefthalf.filled", "dock.rectangle", "puzzlepiece.extension",
                "icloud.and.arrow.up", "exclamationmark.arrow.circlepath", "arrow.uturn.backward", "paperplane", "ellipsis", "megaphone", "textformat", "calendar.badge.plus", "note.text.badge.plus", "checklist", "person.2",
                "photo.badge.plus", "photo.on.rectangle", "arrow.down.circle", "text.magnifyingglass", "checkmark"] {
            #expect(UIImage(systemName: nom) != nil, "symbole inconnu : \(nom)")
        }
    }

    /// Un symbole qui ignore sa valeur montrerait la même onde dans le silence et sous la voix.
    @Test func lOndeSuitLeNiveau() throws {
        func dessin(_ valeur: Double) throws -> Data? { try #require(UIImage(systemName: "waveform", variableValue: valeur)).pngData() }
        #expect(try dessin(0) != dessin(1))
        #expect(try dessin(0) != dessin(0.5))
    }
}
