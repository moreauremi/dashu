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
        let cle = UUID()
        #expect(MessagePont(["type": "photo", "action": "choisir"]) == .photo(.choisir))
        #expect(MessagePont(["type": "photo", "action": "retirer", "cle": cle.uuidString]) == .photo(.retirer(cle)))
        #expect(MessagePont(["type": "image", "fichier": 12, "legende": "x"]) == .image(fichier: 12))
        #expect(MessagePont(["type": "menu", "genre": "blocs", "ouvert": false]) == .menu(nil))
        let citation: [String: Any] = ["id": "citation", "titre": "Citation", "detail": "En retrait", "icone": "b-quote", "raccourci": ">", "groupe": "Blocs"]
        #expect(MessagePont(["type": "menu", "genre": "blocs", "ouvert": true, "requete": "cit", "choix": [citation, citation, ["id": 3]]])
            == .menu(MenuBlocs(requete: "cit", choix: [.init(id: "citation", titre: "Citation", detail: "En retrait", icone: "b-quote", groupe: "Blocs")])))
        #expect(MessagePont(["type": "confirme", "titre": "T", "md": "x"]) == .confirme(titre: "T", md: "x"))
        #expect(MessagePont(["type": "brouillon", "titre": "T", "md": "x", "revision": 4]) == .brouillon(titre: "T", md: "x", revision: 4))
    }

    @Test func messagesRefuses() {
        #expect(MessagePont("pret") == nil)
        #expect(MessagePont(["type": "jeton"]) == nil)
        #expect(MessagePont(["type": "photo", "action": "reessayer", "cle": "x"]) == nil)
        #expect(MessagePont(["type": "image", "fichier": "../1"]) == nil)
        #expect(MessagePont(["type": "menu", "genre": "tableau", "ouvert": false]) == nil, "un genre inconnu s'ignore")
        #expect(MessagePont(["type": "menu", "genre": "blocs", "ouvert": true, "requete": ""]) == nil)
        let bloc: [String: Any] = ["id": "x", "titre": "X"]
        #expect(MessagePont(["type": "menu", "genre": "blocs", "ouvert": true, "requete": "", "choix": Array(repeating: bloc, count: 41)]) == nil)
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

    /// Un lien d'autorisation glissé dans une note, même écrit autrement.
    @Test(arguments: [
        "/app/connexion?defi=x", "https://app.survol.dev/app/notes/1", "http://app.survol.dev/app/connexion",
        "https://APP.survol.dev/oauth/authorize", "/%61pp/connexion", "//app.survol.dev/oauth/authorize",
    ])
    func liensDAutorisationRefuses(_ adresse: String) throws {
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

    /// Une adresse nue se touche aussi ; dans du code, elle reste du texte.
    @Test func lesAdressesNuesSontDesLiens() throws {
        let texte = try #require(BlocNote.lire("Voir https://exemple.fr/a, [ici](https://b.fr) et `https://code.fr`.").first).texte
        let liens = texte.runs.filter { $0.link != nil }
        #expect(liens.map { String(texte[$0.range].characters) } == ["https://exemple.fr/a", "ici"])
        #expect(liens.allSatisfy { $0.swiftUI.underlineStyle == .single })
    }

    @Test func tableau() {
        let lignes = BlocNote.lire("| A | B |\n|---|---|\n| 1 | 2 |\n").map(\.genre)
        #expect(lignes == [
            .ligne([AttributedString("A"), AttributedString("B")], entete: true),
            .ligne([AttributedString("1"), AttributedString("2")], entete: false),
        ])
    }

    @Test func tableauPiege() throws {
        let colonnes = 3000
        let markdown = String(repeating: "| a ", count: colonnes) + "|\n" + String(repeating: "|---", count: colonnes) + "|\n"
        guard case .ligne(let cellules, _) = try #require(BlocNote.lire(markdown).first).genre else {
            Issue.record("pas un tableau")
            return
        }
        #expect(cellules.count == BlocNote.colonnesMax)
    }

    /// Exigence 12 : ni HTML, ni image distante.
    @Test func texteHostile() {
        let blocs = lire("<script>alert(1)</script>\n\navant <b onclick=x>gras</b>\n\n![suivi](https://pirate.example/p.png)")
        #expect(!blocs.contains { $0.1.contains("<") || $0.1.contains("alert") })
        #expect(blocs.map(\.0).contains(.image("suivi")))
    }

    @Test func uneImageDuCompteSeCharge() {
        #expect(lire("avant\n\n![Schéma](/files/12/raw#1600x1200)").map(\.0).contains(.image("Schéma", ImageDeNote("/files/12/raw#1600x1200"))))
    }
}

/// Écrit hors connexion, app tuée, note rouverte avant que le brouillon soit parti.
/// « Nouvelle note » : rien pour une page vide, jamais un texte perdu, jamais deux notes.
@MainActor
struct NouvellePageTests {
    /// Le serveur d'essai, dont on peut couper le réseau ou perdre la réponse à une création.
    private final class Reseau: Transport, @unchecked Sendable {
        let essai = TransportEssai()
        private let verrou = NSLock()
        private var _coupe = false
        private var _perdre = false
        private var _creations = 0
        private var _cles = false
        private func avec<T>(_ f: () -> T) -> T { verrou.lock(); defer { verrou.unlock() }; return f() }
        var coupe: Bool { get { avec { _coupe } } set { avec { _coupe = newValue } } }
        var perdreLaReponse: Bool { get { avec { _perdre } } set { avec { _perdre = newValue } } }
        var creations: Int { avec { _creations } }
        /// `note_keys` dans `/moi`.
        var cles: Bool { get { avec { _cles } } set { avec { _cles = newValue } } }

        func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
            if coupe { throw URLError(.notConnectedToInternet) }
            let reponse = try await essai.envoyer(r)
            if r.url?.path().hasSuffix("/moi") == true, var moi = try JSONSerialization.jsonObject(with: reponse.0) as? [String: Any] {
                moi["note_keys"] = cles
                return (try JSONSerialization.data(withJSONObject: moi), reponse.1)
            }
            guard r.httpMethod == "POST", r.url?.path().hasSuffix("/notes") == true else { return reponse }
            avec { _creations += 1 }
            if perdreLaReponse {
                perdreLaReponse = false
                throw URLError(.networkConnectionLost)
            }
            return reponse
        }
    }

    private let dossier = URL.temporaryDirectory.appending(path: UUID().uuidString)
    private var brouillons: Brouillons { Brouillons(dossier: dossier.appending(path: "brouillons")) }

    private func session(_ reseau: Reseau) -> Session {
        Session(
            serveur: URL(string: "https://essai.invalid")!, transport: reseau, coffre: CoffreMemoire(renouvellement: "essai"),
            cache: Cache(dossier: dossier.appending(path: "cache"))
        )
    }

    private func page(_ session: Session) -> PriseDeNote {
        PriseDeNote(session: session, compte: 1, espace: "perso", brouillons: brouillons)
    }

    /// Le crayon d'un cours : le titre donné ne suffit pas à faire une note.
    @Test func leTitreDUnCoursSeulNeLaisseRien() async throws {
        let reseau = Reseau()
        let prise = PriseDeNote(session: session(reseau), compte: 1, espace: "ecole", brouillons: brouillons, titre: "Réseaux · 8 janvier")
        #expect(prise.titre == "Réseaux · 8 janvier" && prise.vide)
        prise.garder()
        #expect(brouillons.tous.isEmpty)
        #expect(try await prise.creer() == nil)
        #expect(reseau.creations == 0)
        prise.corps = "Le routage"
        #expect(!prise.vide)
        prise.garder()
        #expect(brouillons.tous.first?.brouillon.titre == "Réseaux · 8 janvier")
    }

    /// Dans la même salle sans réseau, puis une fois la note partie : le crayon retrouve toujours la même.
    @Test func leCrayonRetrouveLaMemeNote() async throws {
        let reseau = Reseau()
        let session = session(reseau)
        let espaces = EspaceActif(session: session)
        await espaces.charger()
        let agenda = ModeleAgenda(session: session, espaces: espaces)
        await agenda.charger(agenda.mois)
        var cours = try #require(agenda.evenements(autourDe: agenda.jour, mois: 0...0).first { $0.event == nil && !$0.all_day && $0.space == "ecole" })
        // Un titre à part : les brouillons de l'app d'essai sont partagés entre les tests.
        cours.subject = "Cours \(UUID().uuidString)"
        let notes = ModeleNotes(session: session, espaces: espaces)

        reseau.coupe = true
        #expect(notes.prendreUneNote(sur: cours) == .nouvellePage)
        let page = try #require(notes.prise)
        #expect(page.titre.hasPrefix(cours.subject))
        page.corps = "Écrit sans réseau"
        await notes.fermer()
        #expect(notes.prise == nil)
        #expect(notes.prendreUneNote(sur: cours) == .nouvellePage)
        #expect(notes.prise?.corps == "Écrit sans réseau")
        #expect(notes.prise?.cle == page.cle, "la même page, pas une seconde")

        // Le réseau revient : la note se crée, une fois, et le crayon l'ouvre.
        reseau.coupe = false
        // La sortie de tout à l'heure finit d'abord son essai manqué.
        for _ in 0..<200 where notes.prise?.envoi == true { try await Task.sleep(for: .milliseconds(10)) }
        await notes.terminerLaPrise(ecrire: false)
        let creee = try #require(notes.ouverte)
        await notes.fermer()
        #expect(notes.prendreUneNote(sur: cours)?.note?.id == creee.id)
        #expect(reseau.creations == 1)
    }

    @Test func unePageVideNeLaisseRien() async throws {
        let reseau = Reseau()
        let prise = page(session(reseau))
        prise.corps = "  \n"
        prise.garder()
        #expect(brouillons.tous.isEmpty)
        let note = try await prise.creer()
        #expect(note == nil)
        #expect(reseau.creations == 0)
    }

    @Test func leFichierPartAvecLaNoteEtNeRevientPas() async throws {
        let prise = page(session(Reseau()))
        prise.titre = "Cours"
        prise.corps = "une\ndeux"
        prise.garder()
        #expect(brouillons.tous.count == 1)
        let creee = try await prise.creer()
        #expect(creee?.body_md == "une\n\ndeux")
        prise.garder()
        #expect(brouillons.tous.isEmpty, "l'écran qui s'en va ne récrit pas le texte")
    }

    @Test func sansReseauLeTexteAttendPuisPartUneSeuleFois() async throws {
        let reseau = Reseau()
        reseau.coupe = true
        let session = session(reseau)
        do {
            let prise = page(session)
            prise.titre = "Tunnel"
            await #expect(throws: ErreurSurvol.horsLigne) { _ = try await prise.creer() }
            reseau.coupe = false
            await session.client.reseauRevenu()
            _ = try await brouillons.envoyer(client: session.client, compte: 1)
            #expect(reseau.creations == 0, "la page est encore ouverte : son texte n'est pas fini")
            withExtendedLifetime(prise) {}
        }
        _ = try await brouillons.envoyer(client: session.client, compte: 2)
        #expect(reseau.creations == 0, "jamais depuis un autre compte")
        _ = try await brouillons.envoyer(client: session.client, compte: 1)
        _ = try await brouillons.envoyer(client: session.client, compte: 1)
        #expect(reseau.creations == 1)
        #expect(brouillons.tous.isEmpty)
    }

    // MARK: La clé d'envoi (`note_keys`)

    private func avecCles(_ reseau: Reseau) async throws -> Session {
        reseau.cles = true
        let session = session(reseau)
        let flux: AsyncThrowingStream<Lu<Moi>, Error> = session.client.lire("/moi", [:])
        for try await _ in flux {}
        return session
    }

    private func titres(_ session: Session, contenant mot: String) async throws -> [String] {
        var notes: [ResumeNote] = []
        let flux: AsyncThrowingStream<Lu<[ResumeNote]>, Error> = session.client.lire("/notes", [:])
        for try await lu in flux { notes = lu.valeur }
        return notes.map(\.title).filter { $0.contains(mot) }
    }

    /// La page d'avant est perdue, sa réponse aussi ; on a continué d'écrire : une seule note, avec tout le texte.
    @Test func leTexteTapeApresUneReponsePerdueRejointLaMemeNote() async throws {
        let reseau = Reseau()
        let session = try await avecCles(reseau)
        reseau.perdreLaReponse = true
        do {
            let prise = page(session)
            (prise.titre, prise.corps) = ("Clé", "un")
            await #expect(throws: ErreurSurvol.horsLigne) { _ = try await prise.creer() }
            prise.corps = "un deux"
            prise.garder()
        }
        await session.client.reseauRevenu()
        try await brouillons.envoyerLesNouvelles(client: session.client, compte: 1)
        #expect(brouillons.tous.isEmpty)
        #expect(try await titres(session, contenant: "Clé") == ["Clé"])
        let note = try #require(Brouillons.creees.last { $0.note.title == "Clé" }?.note.id)
        var lue: Note?
        let flux: AsyncThrowingStream<Lu<Note>, Error> = session.client.lire("/notes/\(note)", [:])
        for try await lu in flux { lue = lu.valeur }
        #expect(lue?.body_md == "un deux")
    }

    /// Créée, réponse perdue, puis supprimée ailleurs : ni elle ni son fichier ne reviennent.
    @Test func uneNoteSupprimeeAilleursNeRevientPas() async throws {
        let reseau = Reseau()
        let session = try await avecCles(reseau)
        reseau.perdreLaReponse = true
        let prise = page(session)
        prise.titre = "Supprimée"
        await #expect(throws: ErreurSurvol.horsLigne) { _ = try await prise.creer() }
        await session.client.reseauRevenu()
        var notes: [ResumeNote] = []
        let flux: AsyncThrowingStream<Lu<[ResumeNote]>, Error> = session.client.lire("/notes", [:])
        for try await lu in flux { notes = lu.valeur }
        try await session.client.supprimer("/notes/\(try #require(notes.first { $0.title == "Supprimée" }).id)")
        #expect(try await prise.creer() == nil)
        prise.garder()
        #expect(brouillons.tous.isEmpty)
        #expect(try await titres(session, contenant: "Supprimée").isEmpty)
    }

    /// Changée ici et ailleurs, ou supprimée ailleurs, après une réponse perdue : le texte tapé ici devient une note à part.
    @Test(arguments: [false, true])
    func leTexteTapeNeSePerdJamais(supprimee: Bool) async throws {
        let reseau = Reseau()
        let session = try await avecCles(reseau)
        reseau.perdreLaReponse = true
        let prise = page(session)
        (prise.titre, prise.corps) = ("Partagée", "un")
        await #expect(throws: ErreurSurvol.horsLigne) { _ = try await prise.creer() }
        await session.client.reseauRevenu()
        var notes: [ResumeNote] = []
        let flux: AsyncThrowingStream<Lu<[ResumeNote]>, Error> = session.client.lire("/notes", [:])
        for try await lu in flux { notes = lu.valeur }
        let id = try #require(notes.first { $0.title == "Partagée" }).id
        if supprimee {
            try await session.client.supprimer("/notes/\(id)")
        } else {
            let _: Note = try await session.client.ecrire(.patch, "/notes/\(id)", ModifNote(body_md: "ailleurs"))
        }
        prise.corps = "un deux"
        let rendue = try #require(try await prise.creer())
        #expect(rendue.body_md == (supprimee ? "un deux" : "ailleurs"))
        let copie = "Partagée (copie de l’iPhone)"
        #expect(try await titres(session, contenant: "Partagée").sorted() == (supprimee ? [copie] : ["Partagée", copie]))
        #expect(brouillons.tous.isEmpty)
    }

    /// Une copie, elle aussi, se crée une seule fois.
    @Test func uneCopieRenvoyeeNeFaitPasDeuxNotes() async throws {
        let reseau = Reseau()
        let session = try await avecCles(reseau)
        try brouillons.garder(Brouillon(compte: 1, note: 1, espace: "ecole", titre: "Conflit", md: "écrit ici", revision: 2))
        reseau.perdreLaReponse = true
        await #expect(throws: ErreurSurvol.horsLigne) { _ = try await brouillons.envoyer(client: session.client, compte: 1) }
        // Mis de côté entre-temps, comme à l'ouverture de la note.
        try brouillons.mettreDeCote(note: 1)
        await session.client.reseauRevenu()
        _ = try await brouillons.envoyer(client: session.client, compte: 1)
        #expect(brouillons.tous.isEmpty)
        #expect(try await titres(session, contenant: "Conflit").count == 1)
    }

    @Test func uneReponsePerdueNeFaitPasDeuxNotes() async throws {
        let reseau = Reseau()
        reseau.perdreLaReponse = true
        let prise = page(session(reseau))
        prise.titre = "Une seule"
        prise.corps = "texte"
        await #expect(throws: ErreurSurvol.horsLigne) { _ = try await prise.creer() }
        let note = try await prise.creer()
        #expect(note?.title == "Une seule")
        #expect(reseau.creations == 1)
        #expect(brouillons.tous.isEmpty)
    }
}

@MainActor
struct BrouillonALaReouvertureTests {
    private struct SansReseau: Transport {
        func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) { throw URLError(.notConnectedToInternet) }
    }

    private let dossier = URL.temporaryDirectory.appending(path: UUID().uuidString)
    private var brouillons: Brouillons { Brouillons(dossier: dossier.appending(path: "brouillons")) }
    /// Ce que la première vie de l'app a laissé (`note_1.json` est à la révision 4).
    private let ecrit = Brouillon(compte: 1, note: 1, espace: "ecole", titre: "Cours", md: "écrit dans le tunnel", revision: 4)

    /// L'app relancée : rien en mémoire, seulement les fichiers.
    private func rouvrir(_ transport: any Transport) async -> ModeleNote { await rouvrirAvecSession(transport).note }

    private func rouvrirAvecSession(_ transport: any Transport) async -> (note: ModeleNote, session: Session) {
        let session = Session(
            serveur: URL(string: "https://essai.invalid")!, transport: transport,
            coffre: CoffreMemoire(renouvellement: "essai"), cache: Cache(dossier: dossier.appending(path: "cache"))
        )
        let espaces = EspaceActif(session: session)
        await espaces.charger()
        let note = ModeleNote(
            id: 1, titre: "Cours", espace: "ecole", epinglee: false, session: session, espaces: espaces, brouillons: brouillons
        ) { _ in }
        return (note, session)
    }

    @Test func laPageQuiSOuvreNEffaceRien() async throws {
        try brouillons.garder(ecrit)
        let note = await rouvrir(SansReseau())
        note.editeur.recevoir(.pret(version: 1, schema: 1))
        note.editeur.recevoir(.etat(.enregistre, fige: false))
        #expect(brouillons.lire(note: 1) == ecrit)
        // Un autre texte est enregistré : ce n'est pas celui-là.
        note.editeur.recevoir(.confirme(titre: "Cours", md: "autre chose"))
        #expect(brouillons.lire(note: 1) == ecrit)
        note.editeur.recevoir(.confirme(titre: "Cours", md: ecrit.md))
        #expect(brouillons.lire(note: 1) == nil)
    }

    /// La confirmation arrive après une frappe de plus : le brouillon garde la version la plus récente.
    @Test func uneConfirmationEnRetardNEffacePasLaSuite() async throws {
        let note = await rouvrir(TransportEssai())
        note.editeur.recevoir(.brouillon(titre: "Cours", md: "un", revision: 4))
        note.editeur.recevoir(.brouillon(titre: "Cours", md: "un deux", revision: 4))
        note.editeur.recevoir(.confirme(titre: "Cours", md: "un"))
        #expect(brouillons.lire(note: 1)?.md == "un deux")
        note.editeur.recevoir(.confirme(titre: "Cours", md: "un deux"))
        #expect(brouillons.lire(note: 1) == nil)
    }

    @Test func unMessageEnVolNeRecreeRienApresLaDeconnexion() async {
        let (note, session) = await rouvrirAvecSession(TransportEssai())
        note.editeur.recevoir(.brouillon(titre: "Cours", md: "un", revision: 4))
        #expect(brouillons.lire(note: 1) != nil)
        await session.seDeconnecter()
        brouillons.effacerTout()
        note.editeur.recevoir(.brouillon(titre: "Cours", md: "un deux", revision: 4))
        #expect(brouillons.tous.isEmpty)
    }

    /// `/moi` n'a pas répondu : pas d'écriture, et un texte qui ne peut pas être gardé se dit.
    @Test func sansCompteConnuRienNEstPromis() async {
        let note = await rouvrir(SansReseau())
        #expect(!note.peutModifier)
        note.editeur.recevoir(.brouillon(titre: "Cours", md: "un", revision: 4))
        #expect(brouillons.tous.isEmpty)
        guard case .message = note.annonce else {
            Issue.record("l'échec n'est pas dit")
            return
        }
    }

    @Test func sansReseauLAncienTexteEstMisDeCote() async throws {
        try brouillons.garder(ecrit)
        let note = await rouvrir(SansReseau())
        await note.charger()
        try brouillons.garder(Brouillon(compte: 1, note: 1, espace: "ecole", titre: "Cours", md: "nouveau", revision: 5))
        #expect(Set(brouillons.tous.map(\.brouillon.md)) == ["écrit dans le tunnel", "nouveau"])
    }

    @Test func avecLeReseauLeTexteEstDansLaNote() async throws {
        let transport = TransportEssai()
        var moi: Moi?
        let client = ClientAPI(
            base: URL(string: "https://essai.invalid")!, transport: transport,
            coffre: CoffreMemoire(renouvellement: "essai"), cache: Cache(dossier: dossier.appending(path: "autre"))
        )
        let flux: AsyncThrowingStream<Lu<Moi>, Error> = client.lire("/moi", [:])
        for try await lu in flux { moi = lu.valeur }
        let compte = try #require(moi?.id)
        try brouillons.garder(Brouillon(compte: compte, note: 1, espace: "ecole", titre: "Cours", md: ecrit.md, revision: 4))
        let note = await rouvrir(transport)
        await note.charger()
        #expect(note.note?.body_md == ecrit.md)
        #expect(brouillons.tous.isEmpty)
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

    @Test func misDeCoteIlNEstPasEcrase() throws {
        try brouillons.garder(brouillon(1, revision: 4))
        try brouillons.mettreDeCote(note: 1)
        #expect(brouillons.lire(note: 1) == nil)
        try brouillons.garder(brouillon(1, revision: 6))
        #expect(brouillons.tous.map { $0.brouillon.revision ?? 0 }.sorted() == [0, 6])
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

    @Test func lEssaiASonPropreDossier() {
        #expect(Brouillons.pour(essai: true).dossier != Brouillons.pour(essai: false).dossier)
    }

    @Test func titreDeCopieBorne() {
        #expect(Brouillons.titreDeCopie(String(repeating: "a", count: 300)).count == 200)
        #expect(Brouillons.titreDeCopie("") == "Sans titre (copie de l’iPhone)")
    }
}

@Suite(.serialized)
struct PartageTests {
    @Test func lExportSEfface() throws {
        let fichier = try Partage.ecrire(titre: "../../Library/cours : VLAN", md: "texte")
        #expect(fichier.pathComponents.dropLast() == Partage.dossier.pathComponents[...])
        #expect(try String(contentsOf: fichier, encoding: .utf8) == "texte")
        Partage.effacer()
        #expect(!FileManager.default.fileExists(atPath: Partage.dossier.path(percentEncoded: false)))
    }

    @Test func unTitreVideDonneUnNom() throws {
        #expect(try Partage.ecrire(titre: " .. ", md: "").lastPathComponent == "Note.md")
        Partage.effacer()
    }
}

struct ApercuTests {
    private func apercu(_ titre: String, _ extrait: String) throws -> String {
        let brut = try JSONSerialization.data(withJSONObject: [
            "id": 1, "title": titre, "space": "ecole", "pinned": false, "tags": [String](), "excerpt": extrait,
            "updated_at": "2027-01-13T08:12:30+01:00",
        ])
        return try JSONDecoder().decode(ResumeNote.self, from: brut).apercu
    }

    @Test func sansTitreRepeteNiMarques() throws {
        #expect(try apercu("Cours VLAN", "Cours VLAN Un **VLAN** sépare des *machines*") == "Un VLAN sépare des machines")
        #expect(try apercu("", "Penser à Rayan") == "Penser à Rayan")
        #expect(try apercu("Seul", "Seul") == "")
    }
}
