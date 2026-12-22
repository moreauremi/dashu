import Foundation
import Testing
@testable import SurvolKit

@Suite struct MessagerieTests {
    static let moi = 1

    func message(_ id: Int, de auteur: Int = 2, _ texte: String = "x", at: Int = 1_800_000_000, cle: String? = nil, evenement: String? = nil) -> Message {
        Message(id: id, conversation: 7, author: Personne(id: auteur, name: "P\(auteur)", initials: "P", color: "teal"), text: texte,
                event: evenement, key: cle, reply_to: nil, reactions: [], at: at, edited: false, deleted: false)
    }

    func conversation(_ ids: [Int], plus: Bool = false, lus: [Int?] = [0, 0]) -> Conversation {
        Conversation(id: 7, kind: "groupe", title: "G", muted: false, owner: false, state: "open",
                     members: lus.enumerated().map { MembreConversation(id: $0.offset + 1, name: "P", initials: "P", color: "teal", pending: false, read: $0.element, owner: false) },
                     messages: ids.map { message($0) }, more: plus)
    }

    // MARK: L'accord

    @Test func lAccordEstFacultatifDansLesDeuxReponses() throws {
        func lire<T: Decodable>(_ json: String) throws -> T { try JSONDecoder().decode(T.self, from: Data(json.utf8)) }
        let ouverte: ListeConversations = try lire(#"{"conversations":[],"unread":0}"#)
        #expect(ouverte.agreement == nil)
        let fermee: ListeConversations = try lire(#"{"conversations":[],"unread":0,"agreement":{"version":"1","title":"T","paragraphs":["a","b"],"agree":"Oui"}}"#)
        #expect(fermee.agreement?.paragraphs == ["a", "b"])
        let donne: ReglagesMessages = try lire(#"{"read_receipts":true,"agreement":{"accepted_at":1800000000,"withdraw":"W"}}"#)
        #expect(donne.agreement?.accepted_at == 1_800_000_000)
        #expect(fermee.agreement?.decline == nil, "déjà refusé : pas de bouton de refus")
        let sansDate: ReglagesMessages = try lire(#"{"read_receipts":true,"agreement":{"accepted_at":null,"withdraw":"W"}}"#)
        #expect(sansDate.agreement != nil && sansDate.agreement?.accepted_at == nil, "l'accord sans date se retire aussi")
        // Régler « Lu » ne renvoie jamais l'accord.
        #expect(String(decoding: try JSONEncoder().encode(ReglagesMessages(read_receipts: true)), as: UTF8.self) == #"{"read_receipts":true}"#)
    }

    // MARK: Les demandes

    @Test func unNomSeDemandeEntierEtSansSupposer() {
        #expect(DemandesMessages.nom("@karim.b") == "karim.b")
        #expect(DemandesMessages.nom(" @abc ") == "abc")
        for refuse in ["", "@", "@ab", "karim.b", "@karim b"] { #expect(DemandesMessages.nom(refuse) == nil, "\(refuse)") }
    }

    @Test func lesDemandesSontFacultatives() throws {
        func lire<T: Decodable>(_ json: String) throws -> T { try JSONDecoder().decode(T.self, from: Data(json.utf8)) }
        let ecole: ListeConversations = try lire(#"{"conversations":[],"unread":0,"requests":null}"#)
        #expect(ecole.requests == nil)
        let perso: ListeConversations = try lire(#"{"conversations":[],"unread":1,"requests":{"enabled":true,"note":"N","received":[{"id":3,"from":{"id":9,"name":"K","initials":"K","color":"teal"},"username":"k.b","at":1}],"sent":[{"username":"x.y","at":2}]}}"#)
        #expect(perso.requests?.received.first?.username == "k.b")
        #expect(perso.requests?.question == nil)
        #expect(try JSONDecoder().decode(EvenementDirect.self, from: Data(#"{"type":"request"}"#.utf8)) == .demande)
        #expect(String(decoding: try JSONEncoder().encode(CorpsAccord(version: "1", requests: nil)), as: UTF8.self) == #"{"version":"1"}"#)
    }

    // MARK: Le fil

    @Test func unMessageArriveASaPlaceEtUneSeuleFois() {
        var fil = FilMessages(conversation([10, 12]))
        let nouveau1 = fil.recevoir(message(13))
        #expect(nouveau1)
        let nouveau2 = fil.recevoir(message(11))
        #expect(nouveau2)
        let nouveau3 = fil.recevoir(message(13, "modifié"))
        #expect(!nouveau3)
        #expect(fil.messages.map(\.id) == [10, 11, 12, 13])
        #expect(fil.messages.last?.text == "modifié")
    }

    @Test func unMessagePlusAncienQueLaPageNeFaitPasDeTrou() {
        var fil = FilMessages(conversation([10, 12], plus: true))
        let nouveau4 = fil.recevoir(message(3))
        #expect(!nouveau4)
        #expect(fil.messages.map(\.id) == [10, 12])
    }

    @Test func leMessageDUneAutreConversationEstIgnore() {
        var fil = FilMessages(conversation([10]))
        let ailleurs = Message(id: 11, conversation: 8, author: nil, text: "", event: nil, key: nil, reply_to: nil, reactions: [], at: 0, edited: false, deleted: false)
        let nouveau5 = fil.recevoir(ailleurs)
        #expect(!nouveau5)
        #expect(fil.messages.count == 1)
    }

    @Test func laRepriseGardeLesAnciensQuiSeTouchent() {
        var fil = FilMessages(conversation([1, 2, 3, 4], plus: false))
        fil.relire(conversation([3, 4, 5], plus: true))
        #expect(fil.messages.map(\.id) == [1, 2, 3, 4, 5])
        #expect(!fil.conversation.more, "le début était déjà là")
    }

    @Test func laRepriseApresUneLongueCoupureRepartDesDerniers() {
        var fil = FilMessages(conversation([1, 2, 3]))
        fil.relire(conversation([60, 61], plus: true))
        #expect(fil.messages.map(\.id) == [60, 61])
        #expect(fil.conversation.more, "le trou reste atteignable par « plus anciens »")
    }

    @Test func ceQuiArrivePendantLaLectureNEstPasPerdu() {
        var fil = FilMessages(conversation([1, 2]))
        fil.recevoir(message(3))
        fil.relire(conversation([1, 2]), entreTemps: [message(3), message(2, "corrigé")])
        #expect(fil.messages.map(\.id) == [1, 2, 3])
        #expect(fil.messages[1].text == "corrigé")
    }

    @Test func lesAnciensSAjoutentAuDebutUneSeuleFois() {
        var fil = FilMessages(conversation([10, 11], plus: true))
        fil.ajouterAnciens(conversation([8, 9]), avant: 10)
        fil.ajouterAnciens(conversation([8, 9]), avant: 10)
        #expect(fil.messages.map(\.id) == [8, 9, 10, 11])
        #expect(!fil.conversation.more)
    }

    @Test func lesMessagesProchesDuMemeAuteurSeSuivent() {
        var c = conversation([])
        let midi = 1_800_000_000
        c.messages = [message(1, at: midi), message(2, at: midi + 60), message(3, de: 1, at: midi + 70), message(4, de: 1, at: midi + 900),
                      message(5, de: 1, at: midi + 86_400), message(6, de: 1, at: midi + 86_410, evenement: "renomme")]
        let lignes = FilMessages(c).lignes()
        #expect(lignes.map(\.suite) == [false, true, false, false, false, false])
        #expect(lignes.map { $0.nouveauJour != nil } == [true, false, false, false, true, false])
    }

    @Test func unEnvoiGardeSaLigneQuandLeServeurLeConfirme() {
        var fil = FilMessages(conversation([1, 2]))
        var file = FileMessages()
        file.ajouter("Bonjour", a: 7, reponse: nil, cle: "cle-a", le: Date(timeIntervalSince1970: 1_800_000_010))
        let avant = fil.lignes(envois: file.envois, moi: Self.moi)
        #expect(avant.count == 3)
        #expect(avant.last?.envoi?.key == "cle-a")
        #expect(avant.last?.message.author?.id == Self.moi)

        fil.recevoir(message(3, de: Self.moi, "Bonjour", at: 1_800_000_011, cle: "cle-a"))
        let croise = fil.lignes(envois: file.envois, moi: Self.moi)
        #expect(croise.map(\.id) == avant.map(\.id), "ni doublon ni changement d'identité")
        #expect(croise.last?.envoi == nil)
        #expect(croise.last?.suite == avant.last?.suite, "sa hauteur ne change pas")
    }

    @Test func laCleReemployeeParUnAutreNeCachePasMonEnvoi() {
        var fil = FilMessages(conversation([1]))
        fil.recevoir(message(2, cle: "cle-a"))
        var file = FileMessages()
        file.ajouter("Bonjour", a: 7, reponse: nil, cle: "cle-a")
        let lignes = fil.lignes(envois: file.envois, moi: Self.moi)
        #expect(lignes.count == 3)
        #expect(Set(lignes.map(\.id)).count == 3)
    }

    @Test func maReactionSePoseSeChangeEtSeRetire() {
        let pose = message(1).reagi("👍", par: Self.moi)
        #expect(pose.reaction(de: Self.moi) == "👍")
        let change = pose.reagi("🎉", par: 5).reagi("🎉", par: Self.moi)
        #expect(change.reactions == [ReactionMessage(emoji: "🎉", users: [5, Self.moi])])
        #expect(change.reagi(nil, par: Self.moi).reactions == [ReactionMessage(emoji: "🎉", users: [5])])
    }

    // MARK: « Lu »

    @Test func luAvanceEtNeReculePas() {
        var fil = FilMessages(conversation([1, 2]))
        fil.recevoir(message(3, de: Self.moi))
        #expect(fil.lecture(de: Self.moi) == nil)
        fil.lu(par: 2, jusqua: 3)
        fil.lu(par: 2, jusqua: 1)
        #expect(fil.lecture(de: Self.moi)?.message == 3)
        #expect(fil.lecture(de: Self.moi)?.lecteurs == 1)
    }

    @Test func luCoupeLeReste() {
        var fil = FilMessages(conversation([1], lus: [0, nil]))
        fil.recevoir(message(3, de: Self.moi))
        fil.lu(par: 2, jusqua: 3)
        #expect(fil.lecture(de: Self.moi) == nil, "un événement en vol ne rallume pas « Lu »")
    }

    @Test func onNeDitLuQueCeQuiLEstPas() {
        var fil = FilMessages(conversation([1, 2]))
        #expect(fil.aLire(par: Self.moi) == 2)
        fil.lu(par: Self.moi, jusqua: 2)
        #expect(fil.aLire(par: Self.moi) == nil)
        #expect(FilMessages(conversation([])).aLire(par: Self.moi) == nil)
    }

    // MARK: Les envois

    @Test func lesEnvoisPartentUnParUnDansLOrdre() {
        var file = FileMessages()
        file.ajouter("un", a: 7, reponse: nil, cle: "a")
        file.ajouter("deux", a: 8, reponse: nil, cle: "b")
        let suivant6 = file.suivant()?.key
        #expect(suivant6 == "a")
        let suivant7 = file.suivant()
        #expect(suivant7 == nil, "le premier n'est pas revenu")
        file.retirer("a")
        let suivant8 = file.suivant()?.key
        #expect(suivant8 == "b")
    }

    @Test func uneCoupureArreteToutPuisToutRepartAvecLesMemesCles() {
        var file = FileMessages()
        for cle in ["a", "b", "c"] { file.ajouter(cle, a: 7, reponse: nil, cle: cle) }
        _ = file.suivant()
        file.couper()
        #expect(file.envois.allSatisfy { $0.etat == .echec && $0.refus == nil })
        let suivant9 = file.suivant()
        #expect(suivant9 == nil)
        file.relancer()
        let suivant10 = file.suivant()?.key
        #expect(suivant10 == "a")
        #expect(file.envois.map(\.key) == ["a", "b", "c"])
    }

    /// Personne bloquée, compte supprimé : le serveur refuse. Rien ne repart tout seul.
    @Test func unRefusAttendUneDecisionEtLaisseLesAutresPartir() {
        var file = FileMessages()
        file.ajouter("un", a: 7, reponse: nil, cle: "a")
        file.ajouter("deux", a: 8, reponse: nil, cle: "b")
        _ = file.suivant()
        file.refuser("a", "Ce message n'a pas pu être envoyé.")
        let suivant11 = file.suivant()?.key
        #expect(suivant11 == "b")
        file.retirer("b")
        file.relancer()
        let suivant12 = file.suivant()
        #expect(suivant12 == nil)
        file.renvoyer("a")
        let suivant13 = file.suivant()?.key
        #expect(suivant13 == "a")
    }

    @Test func laFileSurvitALAppTueePendantUnEnvoi() throws {
        var file = FileMessages()
        file.ajouter("un", a: 7, reponse: CitationMessage(id: 3, name: "P", text: "?"), cle: "a")
        file.noter(brouillon: "à moitié", 7)
        _ = file.suivant()
        var relue = try JSONDecoder().decode(FileMessages.self, from: JSONEncoder().encode(file))
        relue.couper()
        relue.relancer()
        let suivant14 = relue.suivant()?.key
        #expect(suivant14 == "a")
        #expect(relue.brouillon(7) == "à moitié")
        relue.noter(brouillon: "", 7)
        relue.retirer("a")
        #expect(relue.vide)
    }

    @Test func uneCleNeuveEstAccepteeParLeServeur() throws {
        var file = FileMessages()
        file.ajouter("un", a: 7, reponse: nil)
        let cle = try #require(file.envois.first?.key)
        #expect((8...64).contains(cle.utf8.count))
        #expect(cle.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-") })
    }

    @Test func lesEssaisSEspacentJusquATrenteSecondes() {
        #expect(FileMessages.attente(essai: 0, base: 3, hasard: 1) == 3)
        #expect(FileMessages.attente(essai: 2, base: 1, hasard: 0) == 2)
        #expect(FileMessages.attente(essai: 400, base: 1, hasard: 1) == 30)
    }

    // MARK: Le canal

    @Test func lesEvenementsDuServeurSeLisent() throws {
        func lire(_ json: String) throws -> EvenementDirect { try JSONDecoder().decode(EvenementDirect.self, from: Data(json.utf8)) }
        #expect(try lire(#"{"type":"ready"}"#) == .pret)
        #expect(try lire(#"{"type":"gone"}"#) == .fini)
        #expect(try lire(#"{"type":"conversation","conversation":7}"#) == .conversation(7))
        #expect(try lire(#"{"type":"read","conversation":7,"user":2,"up_to":9}"#) == .lu(conversation: 7, compte: 2, jusqua: 9))
        #expect(try lire(#"{"type":"typing","conversation":7,"user":2,"name":"Hugo"}"#) == .ecrit(conversation: 7, compte: 2, nom: "Hugo"))
        #expect(throws: DecodingError.self) { try lire(#"{"type":"demain"}"#) }
        let supprime = try lire(#"{"type":"message","message":{"id":5,"conversation":7,"author":null,"text":"","event":null,"key":null,"reply_to":{"id":null,"name":"","text":"Message d'avant ton arrivée"},"reactions":[],"at":1800000000,"edited":false,"deleted":true}}"#)
        guard case .message(let m) = supprime else { Issue.record("pas un message"); return }
        #expect(m.author == nil && m.deleted && m.reply_to?.id == nil)
    }

    // MARK: Le mode d'essai, par le vrai client

    @Test func unEnvoiRejoueRendLeMemeMessage() async throws {
        let dossier = dossierTemporaire()
        defer { try? FileManager.default.removeItem(at: dossier) }
        let api = ClientAPI(base: URL(string: "https://essai.test")!, transport: TransportEssai(), coffre: CoffreMemoire(renouvellement: "essai"),
                            cache: Cache(dossier: dossier))
        var file = FileMessages()
        file.ajouter("Bonjour", a: 1, reponse: nil)
        let premier = file.suivant()
        let envoi = NouveauMessage(try #require(premier))
        let un: Message = try await api.ecrire(.post, "/messaging/conversations/1/messages", envoi)
        let deux: Message = try await api.ecrire(.post, "/messaging/conversations/1/messages", envoi)
        #expect(un.id == deux.id && un.key == envoi.key)

        let liste = await lireTout(api.lire("/messaging/conversations", [:]) as AsyncThrowingStream<Lu<ListeConversations>, Error>)
        #expect(liste.valeurs.last?.valeur.conversations.first?.invitation == true, "les invitations d'abord")
        #expect(liste.valeurs.last?.valeur.unread == 4, "deux messages, une invitation, une demande")
    }

    @Test func lesAnciennesPagesNeRestentPasSurLeTelephone() async {
        let dossier = dossierTemporaire()
        defer { try? FileManager.default.removeItem(at: dossier) }
        let cache = Cache(dossier: dossier)
        let api = client(FauxServeur(), coffre: CoffreEspion(renouvellement: "R0"), cache: cache)
        _ = await lireTout(api.lire("/messaging/conversations/7", ["before": "50"]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(cache.lire(cle: "/messaging/conversations/7?before=50") == nil)
        _ = await lireTout(api.lire("/messaging/conversations/7", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(cache.lire(cle: "/messaging/conversations/7") != nil)
    }

    @Test func initialesDUnTitre() {
        func initiales(_ titre: String) -> String {
            ResumeConversation(id: 1, kind: "groupe", title: titre, state: "actif", muted: false, unread: 0, at: 0, preview: "", from: nil, from_me: false).initiales
        }
        #expect(initiales("Hugo Lambert Petit") == "HL")
        #expect(initiales("@hugo") == "H")
        #expect(initiales("") == "")
    }
}
