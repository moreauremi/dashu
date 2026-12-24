import Foundation
import Testing

@testable import Survol

/// Chercher un mot dans la note ouverte : tout ce qui se lit se trouve, et le texte ne change pas.
@MainActor
struct RechercheNoteTests {
    private let blocs = BlocNote.lire("# Le réseau\n\nUn **VLAN**, des vlans.\n\n- 👨‍👩‍👧 école\n\n| VLAN | Usage |\n|---|---|\n| 10 | Ecole |\n")

    private func trouver(_ demande: MotsTrouves.Demande, montre: Int = 0) -> MotsTrouves {
        MotsTrouves(demande, titre: "Cours VLAN", blocs: blocs, montre: montre)
    }

    /// Ce qui est surligné, dans l'ordre.
    private func surlignes(_ trouves: MotsTrouves) -> [String] {
        let textes = [trouves.titre] + trouves.blocs.flatMap { bloc in
            if case .ligne(let cellules, _) = bloc.genre { cellules } else { [bloc.texte] }
        }
        return textes.flatMap { texte in texte.runs.filter { $0.swiftUI.backgroundColor != nil }.map { String(texte[$0.range].characters) } }
    }

    @Test func leTitreLeTexteEtLesTableaux() {
        let trouves = trouver(.init(mot: "vlan"), montre: 3)
        #expect(trouves.nombre == 4)
        #expect(surlignes(trouves) == ["VLAN", "VLAN", "vlan", "VLAN"])
        #expect(trouves.visee?.bloc == blocs.first { if case .ligne = $0.genre { true } else { false } }?.id)
        #expect(trouver(.init(mot: "vlan")).visee?.bloc == nil, "le premier est dans le titre")
    }

    @Test func sansAccentsEtApresUnEmoji() {
        #expect(surlignes(trouver(.init(mot: "ecole"))) == ["école", "Ecole"])
        #expect(surlignes(trouver(.init(mot: "réseau"))) == ["réseau"])
    }

    @Test func motsEntiersEtMajuscules() {
        #expect(trouver(.init(mot: "vlan", debutDeMot: true, finDeMot: true)).nombre == 3)
        #expect(trouver(.init(mot: "lan", debutDeMot: true)).nombre == 0)
        #expect(trouver(.init(mot: "VLAN", comparer: .diacriticInsensitive)).nombre == 3)
    }

    @Test func leTexteEtSaMiseEnFormeRestent() {
        let trouves = trouver(.init(mot: "a"))
        #expect(trouves.blocs.map { String($0.texte.characters) } == blocs.map { String($0.texte.characters) })
        let gras = trouver(.init(mot: "vlan")).blocs[1].texte.runs.filter { $0.inlinePresentationIntent == .stronglyEmphasized }
        #expect(gras.count == 1, "le mot surligné reste en gras")
    }

    @Test func lesFlechesFontLeTour() {
        let recherche = RechercheNote()
        recherche.lire(titre: "Cours VLAN", blocs: blocs)
        recherche.avancer(1)
        #expect(recherche.trouves == nil)
        recherche.chercher(.init(mot: "vlan"))
        #expect(recherche.trouves?.nombre == 4)
        // iOS demande le suivant dès que la recherche est faite.
        recherche.avancer(1)
        #expect(recherche.trouves?.visee?.rang == 0)
        recherche.avancer(-1)
        #expect(recherche.trouves?.visee?.rang == 3)
        recherche.avancer(1)
        #expect(recherche.trouves?.visee?.rang == 0)
        recherche.avancer(-1)
        // La note raccourcit pendant la recherche.
        recherche.lire(titre: "VLAN", blocs: [])
        #expect(recherche.trouves?.nombre == 1)
        #expect(recherche.trouves?.visee?.rang == 0)
        recherche.chercher(.init(mot: ""))
        #expect(recherche.trouves == nil)
    }
}
