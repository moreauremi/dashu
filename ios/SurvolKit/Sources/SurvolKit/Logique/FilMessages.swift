// Le fil d'une conversation : dans l'ordre des numéros du serveur, sans doublon ni trou, quel que soit le chemin
// d'un message (relecture, canal en direct, réponse à mon envoi).

import Foundation

public struct FilMessages: Sendable, Equatable {
    public private(set) var conversation: Conversation

    public init(_ conversation: Conversation) { self.conversation = conversation }

    public var messages: [Message] { conversation.messages }

    /// Un message nouveau ou changé, à sa place. Vrai s'il est nouveau.
    @discardableResult
    public mutating func recevoir(_ message: Message) -> Bool {
        guard message.conversation == conversation.id else { return false }
        if let i = messages.firstIndex(where: { $0.id == message.id }) {
            conversation.messages[i] = message
            return false
        }
        // Plus ancien que ce qui est affiché : « Messages plus anciens » le donnera, avec ses voisins.
        if conversation.more, let premier = messages.first, message.id < premier.id { return false }
        conversation.messages.insert(message, at: messages.firstIndex { $0.id > message.id } ?? messages.endIndex)
        return true
    }

    /// Relu après une coupure. Les plus anciens déjà affichés restent seulement s'ils touchent ce qui arrive ; sinon on
    /// repart des derniers. `entreTemps` : reçus par le canal pendant la lecture, que la réponse n'a peut-être pas.
    public mutating func relire(_ neuve: Conversation, entreTemps: [Message] = []) {
        var neuve = neuve
        if neuve.more, let premier = neuve.messages.first?.id, messages.contains(where: { $0.id >= premier }) {
            let gardes = messages.filter { $0.id < premier }
            if !gardes.isEmpty {
                neuve.messages = gardes + neuve.messages
                neuve.more = conversation.more
            }
        }
        conversation = neuve
        for message in entreTemps { recevoir(message) }
    }

    /// Une page demandée avec `before=avant` : ignorée si le fil a changé de début entre-temps.
    public mutating func ajouterAnciens(_ page: Conversation, avant: Int) {
        guard messages.first?.id == avant else { return }
        conversation.messages = page.messages.filter { $0.id < avant } + messages
        conversation.more = page.more
    }

    // MARK: « Lu »

    /// Quelqu'un a lu jusque-là. Un membre dont `read` est nul a coupé « Lu » (ou moi) : il le reste jusqu'à la relecture.
    public mutating func lu(par compte: Int, jusqua: Int) {
        guard let i = conversation.members.firstIndex(where: { $0.id == compte }), let deja = conversation.members[i].read else { return }
        conversation.members[i].read = max(deja, jusqua)
    }

    /// Mon dernier message, s'il est lu, et par combien d'autres.
    public func lecture(de moi: Int) -> (message: Int, lecteurs: Int)? {
        guard let dernier = messages.last(where: { $0.author?.id == moi && $0.event == nil }) else { return nil }
        let lecteurs = conversation.members.count { $0.id != moi && !$0.pending && ($0.read ?? 0) >= dernier.id }
        return lecteurs > 0 ? (dernier.id, lecteurs) : nil
    }

    /// Jusqu'où dire que j'ai lu ; `nil` si le serveur le sait déjà.
    public func aLire(par moi: Int) -> Int? {
        guard let dernier = messages.last?.id else { return nil }
        let deja = conversation.members.first { $0.id == moi }?.read ?? 0
        return dernier > deja ? dernier : nil
    }

    public mutating func taire(_ oui: Bool) { conversation.muted = oui }

    // MARK: Affichage

    public struct Ligne: Identifiable, Sendable, Equatable {
        public let message: Message
        /// Le premier message d'un jour.
        public let nouveauJour: Jour?
        /// Même auteur, moins de cinq minutes après : sous la même heure.
        public let suite: Bool
        /// Mon message, pas encore confirmé par le serveur.
        public let envoi: EnvoiMessage?
        public var id: String { message.ligne }
    }

    /// Les messages, puis mes envois en attente : même forme et même identité, avant et après la confirmation.
    public func lignes(envois: [EnvoiMessage] = [], moi: Int = 0) -> [Ligne] {
        let arrives = Set(messages.filter { $0.author?.id == moi }.compactMap(\.key))
        let attente = envois.filter { !arrives.contains($0.key) }
        let enAttente = attente.enumerated().map { rang, envoi in
            Message(id: -1 - rang, conversation: envoi.conversation, author: Personne(id: moi, name: "", initials: "", color: ""),
                    text: envoi.text, event: nil, key: envoi.key, reply_to: envoi.reply_to, reactions: [],
                    at: envoi.at ?? messages.last?.at ?? 0, edited: false, deleted: false)
        }
        let parCle = Dictionary(attente.map { ($0.key, $0) }, uniquingKeysWith: { premier, _ in premier })
        var avant: (message: Message, jour: Jour)?
        return (messages + enAttente).map { message in
            let jour = message.jour
            let memeJour = avant?.jour == jour
            let suite = memeJour && message.event == nil && avant?.message.event == nil && message.author != nil
                && avant?.message.author?.id == message.author?.id && message.at - (avant?.message.at ?? 0) < 300
            avant = (message, jour)
            return Ligne(message: message, nouveauJour: memeJour ? nil : jour, suite: suite,
                         envoi: message.id < 0 ? message.key.flatMap { parCle[$0] } : nil)
        }
    }
}

extension Message {
    public var horodatage: Horodatage { Horodatage(date: Date(timeIntervalSince1970: TimeInterval(at))) }
    public var jour: Jour { horodatage.jour }
}

extension ResumeConversation {
    public var horodatage: Horodatage { Horodatage(date: Date(timeIntervalSince1970: TimeInterval(at))) }

    /// Les deux premières initiales du titre, comme le serveur les tire d'un nom.
    public var initiales: String {
        title.split(whereSeparator: \.isWhitespace).prefix(2)
            .compactMap { $0.first { $0 != "@" } }.map(String.init).joined().uppercased()
    }
}
