import Testing
import UIKit

@testable import Survol

/// Un nom de symbole faux ne casse pas la compilation : il affiche du vide.
@MainActor
struct SymbolesTests {
    @Test func iconesDesEspacesEtDesOnglets() {
        #expect(PastilleEspace.symboles.count == 12, "les 12 clés de src/spaces/mod.rs")
        for nom in Array(PastilleEspace.symboles.values) + Onglet.allCases.map(\.symbole) {
            #expect(UIImage(systemName: nom) != nil, "symbole inconnu : \(nom)")
        }
    }
}
