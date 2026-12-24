import Foundation
import SurvolKit
import Testing

@testable import Survol

struct AccueilTests {
    @Test(arguments: [(0, "0 min"), (19, "19 min"), (60, "1 h"), (125, "2 h 05"), (150, "2 h 30")])
    func delais(_ minutes: Int, _ texte: String) {
        #expect(Delai.texte(minutes) == texte)
    }

    /// La première lettre cherche déjà ; la ponctuation seule ne compte pas.
    @Test func questionUtile() {
        func question(_ texte: String) -> ModeleRecherche.Question {
            ModeleRecherche.Question(mots: Recherche.mots(texte), espace: "perso")
        }
        #expect(!question("").utile)
        #expect(!question(" ! ").utile)
        #expect(question(" r! ").utile)
        #expect(question("e5").utile)
    }

    /// La première lettre répond avec ce qui est déjà là ; le serveur complète sans déplacer les premières lignes.
    @Test @MainActor func laRechercheRepondDesLaPremiereLettre() async {
        let session = Session(
            serveur: URL(string: "https://essai.invalid")!, transport: TransportEssai(), coffre: CoffreMemoire(renouvellement: "essai"),
            cache: Cache(dossier: URL.temporaryDirectory.appending(path: "recherche-\(UUID().uuidString)"))
        )
        let espaces = EspaceActif(session: session)
        await espaces.charger()
        let modele = ModeleRecherche(session: session, espaces: espaces, taches: nil, agenda: nil)
        await modele.preparer()
        modele.texte = "r"
        let ici = modele.notes.map(\.id)
        #expect(!ici.isEmpty)
        #expect(modele.attend)
        await modele.chercher()
        #expect(!modele.attend)
        #expect(Array(modele.notes.map(\.id).prefix(ici.count)) == ici)
        modele.texte = ""
        #expect(modele.notes.isEmpty && modele.fichiers.isEmpty)
    }

    /// Avec les données d'essai : l'Accueil trouve des cours, des notes, et seulement les tâches dues.
    @Test @MainActor func lAccueilSeRemplit() async {
        let cache = Cache(dossier: URL.temporaryDirectory.appending(path: "accueil-\(UUID().uuidString)"))
        let session = Session(
            serveur: URL(string: "https://essai.invalid")!,
            transport: TransportEssai(),
            coffre: CoffreMemoire(renouvellement: "essai"),
            cache: cache
        )
        let espaces = EspaceActif(session: session)
        await espaces.charger()
        let modele = ModeleAccueil(session: session, espaces: espaces)
        await modele.charger()

        let aujourdhui = Paris.jour(Date())
        #expect(!modele.agenda.evenements(autourDe: aujourdhui, mois: 0...1).isEmpty)
        #expect(modele.notesRecentes?.count == 4)
        let duJour = modele.duJour(aujourdhui)
        #expect(!duJour.isEmpty)
        #expect(duJour.allSatisfy { !$0.done && $0.due_date! <= aujourdhui })
        espaces.slug = "projet-gsb"
        #expect(modele.duJour(aujourdhui).allSatisfy { $0.space == "projet-gsb" })
    }
}
