// Développement et tests seulement : la version livrée n'a ni faux serveur ni coffre en mémoire (ios.yml le contrôle).
#if DEBUG
// La messagerie du mode `-essai`, en mémoire : une conversation à deux, un groupe, une invitation. Pas de canal en direct.
// Signaler et bloquer aussi ; signaler Sacha demande l'accord, comme pour un administrateur de Survol.
// Les données sont ici et non dans `Essai/` : ces JSON-là sont comparés à l'API par les tests du serveur.

import Foundation

struct EssaiMessagerie {
    private struct Fil {
        var conversation: Conversation
        var etat = "actif"
        var parQui: String?
    }

    private static let moi = Personne(id: 1, name: "Lina Perrot", initials: "LP", color: "teal")
    private static let gens = [
        Personne(id: 2, name: "Hugo Lambert", initials: "HL", color: "orange"),
        Personne(id: 3, name: "Inès Caron", initials: "IC", color: "violet"),
        Personne(id: 4, name: "Sacha Morin", initials: "SM", color: "green"),
    ]

    private var fils: [Fil] = []
    private var dernier = 100
    private var lus = true
    /// Donné d'avance : l'écran d'accord se voit en le retirant dans Réglages › Compte, ou avec `-essai-sans-accord`.
    private var accord = !CommandLine.arguments.contains("-essai-sans-accord")
    private var refuse = false
    /// Aussi long qu'un vrai : il se juge en très grand texte. Les vrais mots viennent du serveur.
    private static let texteDAccord = (1...4).map {
        "Paragraphe d'essai numéro \($0). Il remplit la place d'un vrai texte, avec des mots ordinaires et quelques mots plus longs, comme confidentialité ou établissement."
    }
    private var signalements: [SuiviSignalement] = []
    private static let question = QuestionDemandes(title: "Question d'essai ?", help: "Aide d'essai.", yes: "Oui, d'essai", no: "Non, d'essai")
    /// La question se voit avec `-essai-sans-accord` : ailleurs, elle a déjà sa réponse.
    private var demandes = DemandesMessages(enabled: true, question: CommandLine.arguments.contains("-essai-sans-accord") ? EssaiMessagerie.question : nil,
                                            note: "Note d'essai après un envoi.", received: [], sent: [])
    private var bloques: Set<Int> = []

    mutating func repondre(_ route: String, _ ids: [Int], _ query: [String: String], _ corps: [String: Any],
                           maintenant: Date) throws -> (Int, Data) {
        let now = Int(maintenant.timeIntervalSince1970)
        if fils.isEmpty { remplir(now) }
        func json<T: Encodable>(_ v: T) throws -> (Int, Data) { (200, try JSONEncoder().encode(v)) }
        let fait = (204, Data())
        let id = ids.first ?? 0

        switch route {
        case "GET /messaging/conversations" where !accord:
            let texte = AccordMessagerie(version: "essai", title: "Titre d'essai de l'accord", paragraphs: Self.texteDAccord, agree: "J'accepte dès maintenant", decline: refuse ? nil : "Ne pas ouvrir Messages", requests: Self.question)
            return try json(ListeConversations(conversations: [], unread: 0, agreement: texte))
        case "PUT /messaging/agreement", "DELETE /messaging/agreement":
            // Retirer l'accord, puis refuser l'écran qui revient.
            refuse = route.hasPrefix("DELETE") && !accord
            accord = route.hasPrefix("PUT")
            if let oui = corps["requests"] as? Bool { (demandes.enabled, demandes.question) = (oui, nil) }
            return fait
        case "GET /messaging/conversations":
            let liste = fils.filter { $0.etat == "invite" || $0.conversation.groupe || !$0.conversation.messages.isEmpty }
                .map { resume($0, now) }.sorted { ($0.invitation ? 1 : 0, $0.at) > ($1.invitation ? 1 : 0, $1.at) }
            return try json(ListeConversations(conversations: liste, unread: liste.reduce(demandes.received.count) { $0 + ($1.invitation ? 1 : $1.unread) }, requests: demandes))
        case "GET /messaging/people":
            let mots = Recherche.mots(query["q"] ?? "")
            return try json(Self.gens.filter { Recherche.correspond(mots, [$0.name]) })
        case "GET /messaging/settings":
            var reglages = ReglagesMessages(read_receipts: lus)
            if accord { reglages.agreement = AccordDonne(accepted_at: now - 86_400, withdraw: "Texte d'essai du retrait.") }
            return try json(reglages)
        case "PUT /messaging/settings":
            lus = corps["read_receipts"] as? Bool ?? lus
            if let oui = corps["requests"] as? Bool { (demandes.enabled, demandes.question) = (oui, nil) }
            return fait
        case "POST /messaging/requests":
            let nom = corps["username"] as? String ?? ""
            if nom == "hugo.lambert" { return try json(SuiteDemande(conversation: 1)) }
            guard !demandes.sent.contains(where: { $0.username == nom }) else { throw ErreurEssai(code: 400, message: "Essai : déjà demandé.") }
            demandes.sent.insert(DemandeEnvoyee(username: nom, at: now), at: 0)
            return try json(SuiteDemande(conversation: nil))
        case "POST /messaging/requests/#/answer":
            guard let i = demandes.received.firstIndex(where: { $0.id == id }) else { throw Self.absent }
            let demande = demandes.received.remove(at: i)
            guard corps["accept"] as? Bool == true else { return try json(SuiteDemande(conversation: nil)) }
            let ouverte = creer("deux", demande.from.name, [demande.from])
            nouveau(fils.count - 1, demande.from, "", now, evenement: "rejoint")
            return try json(SuiteDemande(conversation: ouverte))
        case "POST /messaging/conversations":
            guard let autre = Self.gens.first(where: { $0.id == corps["user"] as? Int }) else { throw Self.absent }
            if let deja = fils.first(where: { !$0.conversation.groupe && $0.conversation.members.contains { $0.id == autre.id } }) {
                return try json(ConversationCreee(id: deja.conversation.id))
            }
            return try json(ConversationCreee(id: creer("deux", autre.name, [autre])))
        case "POST /messaging/groups":
            let titre = corps["title"] as? String ?? ""
            guard !titre.isEmpty else { throw ErreurEssai(code: 400, message: "Donne un nom au groupe (60 caractères au plus).") }
            let choisis = corps["users"] as? [Int] ?? []
            return try json(ConversationCreee(id: creer("groupe", titre, Self.gens.filter { choisis.contains($0.id) })))
        case "PATCH /messaging/messages/#", "DELETE /messaging/messages/#", "PUT /messaging/messages/#/reaction":
            return try json(try changer(route, id, corps))
        case "GET /reports/reasons":
            return try json([MotifSignalement(id: "harcelement", label: "Harcèlement ou menaces"), MotifSignalement(id: "indesirable", label: "Contenu indésirable ou autre")])
        case "GET /reports": return try json(signalements)
        case "POST /reports":
            if corps["type"] as? String == "person", corps["id"] as? Int == 4, corps["school_reads"] as? Bool != true {
                let accord = AccordEcole(title: "Ton école lira ce signalement.", paragraphs: ["Premier texte d'essai.", "Second texte d'essai."], agree: "D'accord : le référent de mon école lira mon texte")
                return (400, try JSONEncoder().encode(RefusSignalement(error: "Confirme que tu es d'accord, ou n'envoie rien.", school_reads: accord)))
            }
            signalements.insert(SuiviSignalement(id: signalements.count + 1, target: "Essai", reason: "Harcèlement ou menaces", date: "aujourd'hui", status: "Reçu"), at: 0)
            return (201, Data())
        case "GET /blocks": return try json(Self.gens.filter { bloques.contains($0.id) }.map { PersonneBloquee(id: $0.id, name: $0.name) })
        case "GET /blocks/#":
            guard let autre = Self.gens.first(where: { $0.id == id }) else { throw Self.absent }
            return try json(BlocageAVenir(name: autre.name, spaces: .init(mine: ["Projet B2"], theirs: [], unchanged: ["École"])))
        case "PUT /blocks/#", "DELETE /blocks/#":
            if route.hasPrefix("PUT") { bloques.insert(id) } else { bloques.remove(id) }
            for i in fils.indices where !fils[i].conversation.groupe && fils[i].conversation.members.contains(where: { $0.id == id }) {
                fils[i].conversation.state = bloques.contains(id) ? "blocked" : "open"
            }
            return fait
        default: break
        }

        guard let i = fils.firstIndex(where: { $0.conversation.id == id }) else { throw Self.absent }
        switch route {
        case "GET /messaging/conversations/#":
            guard fils[i].etat == "actif" else { throw Self.absent }
            return try json(fils[i].conversation)
        case "POST /messaging/conversations/#/messages":
            let cle = corps["key"] as? String
            if let deja = fils[i].conversation.messages.first(where: { $0.key == cle }) { return try json(deja) }
            let cite = fils[i].conversation.messages.first { $0.id == corps["reply_to"] as? Int }
            let message = nouveau(i, Self.moi, corps["text"] as? String ?? "", now, cle: cle,
                                  cite: cite.map { CitationMessage(id: $0.id, name: $0.author?.name ?? "Compte supprimé", text: $0.text) })
            return try json(message)
        case "POST /messaging/conversations/#/read":
            if let m = fils[i].conversation.members.firstIndex(where: { $0.id == Self.moi.id }) {
                fils[i].conversation.members[m].read = corps["up_to"] as? Int
            }
        case "POST /messaging/conversations/#/mute": fils[i].conversation.muted = corps["muted"] as? Bool ?? false
        case "POST /messaging/conversations/#/answer":
            if corps["accept"] as? Bool == true { fils[i].etat = "actif" } else { fils.remove(at: i) }
        case "POST /messaging/conversations/#/leave": fils.remove(at: i)
        default: throw Self.absent
        }
        return fait
    }

    private static var absent: ErreurEssai { ErreurEssai(code: 404, message: "conversation introuvable") }

    private func resume(_ fil: Fil, _ now: Int) -> ResumeConversation {
        let c = fil.conversation
        let fin = c.messages.last { $0.event == nil }
        let lu = c.members.first { $0.id == Self.moi.id }?.read ?? 0
        return ResumeConversation(
            id: c.id, kind: c.kind, title: c.title, state: fil.etat, muted: c.muted,
            unread: c.messages.count { $0.id > lu && $0.author?.id != Self.moi.id && $0.event == nil }, at: fin?.at ?? now,
            preview: fin.map { $0.deleted ? "Message supprimé" : $0.text } ?? "", from: fil.parQui ?? fin?.author?.name,
            from_me: fin?.author?.id == Self.moi.id
        )
    }

    private mutating func changer(_ route: String, _ id: Int, _ corps: [String: Any]) throws -> Message {
        for i in fils.indices {
            guard let k = fils[i].conversation.messages.firstIndex(where: { $0.id == id }) else { continue }
            var m = fils[i].conversation.messages[k]
            if route.hasPrefix("PUT") {
                m = m.reagi(corps["emoji"] as? String, par: Self.moi.id)
            } else if route.hasPrefix("PATCH") {
                m.text = corps["text"] as? String ?? m.text
                m.edited = true
            } else {
                m.text = ""
                m.reactions = []
                m.deleted = true
            }
            fils[i].conversation.messages[k] = m
            return m
        }
        throw Self.absent
    }

    private mutating func creer(_ genre: String, _ titre: String, _ autres: [Personne]) -> Int {
        let id = (fils.map(\.conversation.id).max() ?? 0) + 1
        let membres = ([Self.moi] + autres).map {
            MembreConversation(id: $0.id, name: $0.name, initials: $0.initials, color: $0.color, pending: false, read: 0, owner: false)
        }
        fils.append(Fil(conversation: Conversation(id: id, kind: genre, title: titre, muted: false, owner: false, state: "open",
                                                  members: membres, messages: [], more: false)))
        return id
    }

    @discardableResult
    private mutating func nouveau(_ i: Int, _ auteur: Personne, _ texte: String, _ at: Int, cle: String? = nil,
                                  cite: CitationMessage? = nil, reactions: [ReactionMessage] = [], evenement: String? = nil) -> Message {
        dernier += 1
        let m = Message(id: dernier, conversation: fils[i].conversation.id, author: auteur, text: texte, event: evenement, key: cle,
                        reply_to: cite, reactions: reactions, at: at, edited: false, deleted: false)
        fils[i].conversation.messages.append(m)
        return m
    }

    private mutating func remplir(_ now: Int) {
        let (hugo, ines, sacha) = (Self.gens[0], Self.gens[1], Self.gens[2])
        _ = creer("deux", hugo.name, [hugo])
        nouveau(0, hugo, "Salut, tu as fini le TP réseau ?", now - 90_000)
        let question = nouveau(0, Self.moi, "Presque. Il me reste le schéma des VLAN.", now - 89_800, reactions: [ReactionMessage(emoji: "👍", users: [2])])
        nouveau(0, hugo, "Je peux te relire ce soir.", now - 3_700,
                cite: CitationMessage(id: question.id, name: Self.moi.name, text: question.text))
        nouveau(0, Self.moi, "Merci, voilà mes notes : https://essai.invalid/notes/1", now - 3_600)
        fils[0].conversation.members[0].read = dernier
        fils[0].conversation.members[1].read = dernier

        _ = creer("groupe", "Projet B2", [hugo, ines])
        nouveau(1, ines, "On se retrouve à 14 h en salle 204 ?", now - 1_200, reactions: [ReactionMessage(emoji: "🎉", users: [2])])
        nouveau(1, hugo, "Ça marche. J'apporte la maquette.", now - 1_100)

        demandes.received = [DemandeRecue(id: 1, from: Personne(id: 5, name: "Karim Benali", initials: "KB", color: "blue"), username: "karim.b", at: now - 600)]

        _ = creer("groupe", "Révisions de maths", [sacha])
        fils[2].etat = "invite"
        fils[2].parQui = sacha.name
    }
}
#endif
