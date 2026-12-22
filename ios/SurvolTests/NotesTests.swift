import Foundation
import SurvolKit
import Testing

@testable import Survol

/// Le contenu d'un camarade est hostile par principe : ce que la page dit, et où mène un lien.
struct PontTests {
    @Test func messagesPrevus() {
        #expect(MessagePont(["type": "pret", "version": 1, "schema": 1]) == .pret(version: 1, schema: 1))
        #expect(MessagePont(["type": "etat", "valeur": "hors_ligne", "fige": true]) == .etat(.horsLigne, fige: true))
        #expect(
            MessagePont(["type": "selection", "actifs": ["strong", "inconnu"], "annuler": true, "retablir": false])
                == .selection(actifs: [.gras], annuler: true, retablir: false)
        )
        #expect(
            MessagePont(["type": "pairs", "liste": [["nom": "Inès", "initiales": "IN", "couleur": "teal"], ["nom": 3]]])
                == .pairs([.init(nom: "Inès", initiales: "IN", couleur: "teal")])
        )
        #expect(MessagePont(["type": "brouillon", "titre": "T", "md": "x", "revision": 4]) == .brouillon(titre: "T", md: "x", revision: 4))
    }

    @Test func messagesRefuses() {
        #expect(MessagePont("pret") == nil)
        #expect(MessagePont(["type": "jeton"]) == nil)
        #expect(MessagePont(["type": "etat", "valeur": "autre", "fige": false]) == nil)
        #expect(MessagePont(["type": "brouillon", "titre": "T", "md": "x"]) == nil)
        let tropLong = String(repeating: "a", count: MessagePont.tailleMax + 1)
        #expect(MessagePont(["type": "brouillon", "titre": "T", "md": tropLong, "revision": 1]) == nil)
        #expect(MessagePont(["type": "pairs", "liste": Array(repeating: ["nom": "a"], count: 21)]) == nil)
    }

    private static let serveur = URL(string: "https://app.survol.dev")!

    @Test(arguments: [
        "tel:0600000000", "sms:0600000000", "file:///etc/passwd", "javascript:alert(1)", "data:text/html,x",
        "dev.survol.app:/retour?code=x", "itms-apps://x",
    ])
    func liensRefuses(_ adresse: String) throws {
        #expect(LienNote(try #require(URL(string: adresse)), serveur: Self.serveur) == nil)
    }

    @Test func liensOuverts() throws {
        func lien(_ adresse: String) throws -> LienNote? { LienNote(try #require(URL(string: adresse)), serveur: Self.serveur) }
        #expect(try lien("/notes/12") == .note(12))
        #expect(try lien("https://app.survol.dev/e/ecole/notes/12") == .note(12))
        #expect(try lien("https://app.survol.dev.pirate.example/notes/12") == .web(URL(string: "https://app.survol.dev.pirate.example/notes/12")!))
        #expect(try lien("/files/3") == .web(URL(string: "https://app.survol.dev/files/3")!))
        #expect(try lien("mailto:a@b.fr") == .courriel(URL(string: "mailto:a@b.fr")!))
    }
}

struct BlocsMarkdownTests {
    private func lire(_ markdown: String) -> [(BlocNote.Genre, String)] {
        BlocNote.lire(markdown).map { ($0.genre, String($0.texte.characters)) }
    }

    @Test func titresListesEtCode() {
        let blocs = lire("# Un\n\nTexte **gras**.\n\n- a\n  - b\n\n3. c\n\n- [x] fait\n- [ ] à faire\n\n> cité\n\n---\n\n```\nvlan 30\n name x\n```\n")
        #expect(blocs.map(\.0) == [
            .titre(1), .texte, .puce(niveau: 1), .puce(niveau: 2), .numero(3, niveau: 1),
            .tache(faite: true, niveau: 1), .tache(faite: false, niveau: 1), .citation, .separateur, .code,
        ])
        #expect(blocs[1].1 == "Texte gras.")
        #expect(blocs[5].1 == "fait")
        #expect(blocs.last?.1 == "vlan 30\n name x")
    }

    @Test func tableau() {
        let lignes = BlocNote.lire("| A | B |\n|---|---|\n| 1 | 2 |\n").map(\.genre)
        #expect(lignes == [
            .ligne([AttributedString("A"), AttributedString("B")], entete: true),
            .ligne([AttributedString("1"), AttributedString("2")], entete: false),
        ])
    }

    /// Exigence 12 : ni HTML, ni image distante.
    @Test func texteHostile() {
        let blocs = lire("<script>alert(1)</script>\n\navant <b onclick=x>gras</b>\n\n![suivi](https://pirate.example/p.png)")
        #expect(!blocs.contains { $0.1.contains("<") || $0.1.contains("alert") })
        #expect(blocs.map(\.0).contains(.image("suivi")))
    }
}

/// « Jamais de texte perdu » : ce que devient un brouillon au retour du réseau.
struct BrouillonsTests {
    private let brouillons = Brouillons(dossier: URL.temporaryDirectory.appending(path: UUID().uuidString))

    private func brouillon(_ note: Int, revision: Int?, compte: Int = 1) -> Brouillon {
        Brouillon(compte: compte, note: note, espace: "perso", titre: "Cours", md: "écrit dans le tunnel", revision: revision)
    }

    private func client() -> ClientAPI {
        ClientAPI(
            base: URL(string: "https://essai.invalid")!, transport: TransportEssai(),
            coffre: CoffreMemoire(renouvellement: "essai"), cache: Cache(dossier: brouillons.dossier.appending(path: "cache"))
        )
    }

    @Test func unSeulFichierParNoteMaisChaqueCopieALeSien() throws {
        try brouillons.garder(brouillon(1, revision: 4))
        try brouillons.garder(brouillon(1, revision: 5))
        try brouillons.garder(brouillon(1, revision: nil))
        try brouillons.garder(brouillon(1, revision: nil))
        #expect(brouillons.tous.count == 3)
        #expect(brouillons.lire(note: 1)?.revision == 5)
        brouillons.effacerTout()
        #expect(brouillons.tous.isEmpty)
    }

    @Test func laBonneRevisionRemplace() async throws {
        try brouillons.garder(brouillon(1, revision: 4)) // note_1.json : revision 4
        let copies = try await brouillons.envoyer(client: client(), compte: 1)
        #expect(copies.isEmpty && brouillons.tous.isEmpty)
    }

    @Test func uneRevisionDepasseeDevientUneCopie() async throws {
        try brouillons.garder(brouillon(1, revision: 2))
        let copies = try await brouillons.envoyer(client: client(), compte: 1)
        #expect(copies == ["Cours (copie de l’iPhone)"])
        #expect(brouillons.tous.isEmpty)
    }

    @Test func leTexteDUnAutreCompteEtDeLaNoteOuverteAttendent() async throws {
        try brouillons.garder(brouillon(1, revision: 4, compte: 2))
        try brouillons.garder(brouillon(2, revision: 0))
        _ = try await brouillons.envoyer(client: client(), compte: 1, sauf: 2)
        #expect(brouillons.tous.count == 2)
    }

    @Test func titreDeCopieBorne() {
        #expect(Brouillons.titreDeCopie(String(repeating: "a", count: 300)).count == 200)
        #expect(Brouillons.titreDeCopie("") == "Sans titre (copie de l’iPhone)")
    }
}
