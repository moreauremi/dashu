// La messagerie : `/messaging/…` (src/api/messagerie.rs, src/messagerie/mod.rs). Les instants (`at`) sont en secondes Unix.

import Foundation

public struct Personne: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var name: String
    public var initials: String
    /// Une clé de couleur, comme celles des espaces.
    public var color: String
}

/// Le message auquel un autre répond. `id` nul : il date d'avant mon arrivée, et rien n'en reste.
public struct CitationMessage: Codable, Sendable, Hashable {
    public var id: Int?
    public var name: String
    public var text: String

    public init(id: Int?, name: String, text: String) {
        self.id = id
        self.name = name
        self.text = text
    }
}

public struct ReactionMessage: Codable, Sendable, Hashable, Identifiable {
    public var id: String { emoji }
    public var emoji: String
    public var users: [Int]
}

public struct Message: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public let conversation: Int
    /// `nil` : « Compte supprimé ».
    public var author: Personne?
    public var text: String
    /// Événement d'un groupe : `cree`, `rejoint`, `parti`, `retire`, `renomme`.
    public var event: String?
    /// La clé tirée par l'appareil qui l'a envoyé.
    public var key: String?
    public var reply_to: CitationMessage?
    public var reactions: [ReactionMessage]
    public var at: Int
    public var edited: Bool
    public var deleted: Bool

    /// Les seules que le serveur accepte (`REACTIONS`, src/messagerie/mod.rs).
    public static let emojis = ["👍", "❤️", "😂", "😮", "😢", "🎉"]

    public func reaction(de compte: Int) -> String? { reactions.first { $0.users.contains(compte) }?.emoji }

    /// Le même, avec ma réaction posée, changée ou retirée (`nil`) : l'écran n'attend pas le serveur.
    public func reagi(_ emoji: String?, par compte: Int) -> Message {
        var change = self
        for i in change.reactions.indices { change.reactions[i].users.removeAll { $0 == compte } }
        if let emoji {
            if let i = change.reactions.firstIndex(where: { $0.emoji == emoji }) {
                change.reactions[i].users.append(compte)
            } else {
                change.reactions.append(ReactionMessage(emoji: emoji, users: [compte]))
            }
        }
        change.reactions.removeAll { $0.users.isEmpty }
        return change
    }

    /// La même du premier affichage d'un envoi à sa confirmation : sa ligne ne part pas pour revenir.
    /// Avec son auteur : tout le groupe voit la clé, et quelqu'un pourrait la réemployer.
    public var ligne: String { key.map { "\(author?.id ?? 0)-\($0)" } ?? "m\(id)" }
}

/// Une ligne de la liste.
public struct ResumeConversation: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    /// `groupe`, ou une conversation à deux.
    public var kind: String
    public var title: String
    /// `actif`, ou `invite` : rien ne se lit avant d'accepter.
    public var state: String
    public var muted: Bool
    public var unread: Int
    public var at: Int
    public var preview: String
    /// Qui a écrit le dernier message, ou qui invite.
    public var from: String?
    public var from_me: Bool

    public var groupe: Bool { kind == "groupe" }
    public var invitation: Bool { state == "invite" }
}

public struct ListeConversations: Codable, Sendable, Hashable {
    public var conversations: [ResumeConversation]
    /// La pastille : non lus hors conversations silencieuses, plus les invitations.
    public var unread: Int
    /// Présent : la messagerie attend l'accord du compte, et la liste est vide. Absent : rien à demander.
    public var agreement: AccordMessagerie?
    /// Les demandes par `@nom` ; absent : un compte d'école, un serveur plus ancien, ou pas encore d'accord.
    public var requests: DemandesMessages?
}

/// Recevoir des demandes ? Les mots du serveur ; sans réponse, c'est non.
public struct QuestionDemandes: Codable, Sendable, Hashable {
    public var title: String
    public var help: String
    public var yes: String
    public var no: String
}

public struct DemandeRecue: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var from: Personne
    /// Sans l'arobase. Toujours montré : un nom se choisit, pas un `@nom` déjà pris.
    public var username: String
    public var at: Int
}

public struct DemandeEnvoyee: Codable, Sendable, Hashable, Identifiable {
    public var username: String
    public var at: Int
    public var id: String { username }
}

public struct DemandesMessages: Codable, Sendable, Hashable {
    public var enabled: Bool
    /// À poser une fois ; `nil` : déjà répondu.
    public var question: QuestionDemandes?
    /// À montrer après un envoi. Le serveur répond pareil si le nom n'existe pas : ne rien laisser supposer d'autre.
    public var note: String
    public var received: [DemandeRecue]
    public var sent: [DemandeEnvoyee]

    /// Le `@nom` d'une recherche, sans l'arobase ; `nil` tant qu'il est trop court pour en être un (3 signes). Qu'il existe
    /// ou non ne se dit jamais.
    public static func nom(_ saisie: String) -> String? {
        let mot = saisie.trimmingCharacters(in: .whitespacesAndNewlines)
        guard mot.hasPrefix("@"), mot.count > 3, !mot.contains(where: \.isWhitespace) else { return nil }
        return String(mot.dropFirst())
    }
}

/// La réponse à une demande envoyée ou acceptée : la conversation à ouvrir, s'il y en a une.
public struct SuiteDemande: Codable, Sendable { public let conversation: Int? }

/// `PUT /messaging/agreement`. La réponse à la question est facultative.
public struct CorpsAccord: Encodable, Sendable {
    let version: String
    let requests: Bool?

    public init(version: String, requests: Bool?) {
        self.version = version
        self.requests = requests
    }
}

/// À lire avant d'ouvrir sa messagerie : les mots du serveur, montrés tels quels.
public struct AccordMessagerie: Codable, Sendable, Hashable {
    /// Rendue en acceptant : le serveur refuse l'accord à un texte dépassé.
    public var version: String
    public var title: String
    public var paragraphs: [String]
    /// Les textes des deux boutons ; `decline` est nul si la personne a déjà refusé.
    public var agree: String
    public var decline: String?
    public var requests: QuestionDemandes?
}

/// L'accord déjà donné, tant qu'il peut se retirer.
public struct AccordDonne: Codable, Sendable, Hashable {
    /// `nil` : l'accord vaut sans avoir été demandé (conditions en vigueur).
    public var accepted_at: Int?
    /// Ce que retirer l'accord change.
    public var withdraw: String
}

public struct MembreConversation: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var name: String
    public var initials: String
    public var color: String
    public var pending: Bool
    /// Lu jusqu'à ce message. `nil` : l'un des deux a coupé « Lu », ou bloqué l'autre.
    public var read: Int?
    public var owner: Bool
}

public struct Conversation: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var kind: String
    public var title: String
    public var muted: Bool
    public var owner: Bool
    /// `open` ; `blocked` : j'ai bloqué l'autre ; `gone` : son compte est supprimé. Être bloqué ne se dit pas.
    public var state: String
    public var members: [MembreConversation]
    public var messages: [Message]
    /// Il y a des messages plus anciens.
    public var more: Bool

    public var groupe: Bool { kind == "groupe" }
    public var ouverte: Bool { state == "open" }
}

public struct NouveauMessage: Encodable, Sendable {
    public var text: String
    public var key: String
    public var reply_to: Int?

    public init(_ envoi: EnvoiMessage) {
        text = envoi.text
        key = envoi.key
        reply_to = envoi.reply_to?.id
    }
}

public struct NouveauGroupe: Encodable, Sendable {
    public var title: String
    public var users: [Int]

    public init(title: String, users: [Int]) {
        self.title = title
        self.users = users
    }
}

/// La réponse à une conversation ou un groupe créé.
public struct ConversationCreee: Codable, Sendable { public let id: Int }

/// `GET` et `PUT /messaging/settings`.
public struct ReglagesMessages: Codable, Sendable {
    public var read_receipts: Bool
    /// Absent : aucun accord à retirer.
    public internal(set) var agreement: AccordDonne?

    public init(read_receipts: Bool) { self.read_receipts = read_receipts }
}

/// Ce que dit le canal en direct (`GET /messaging/live`). Il ne fait que prévenir : tout est déjà enregistré.
public enum EvenementDirect: Decodable, Sendable, Equatable {
    case pret
    case message(Message)
    /// La liste, les membres ou le titre ont changé : à relire.
    case conversation(Int)
    case lu(conversation: Int, compte: Int, jusqua: Int)
    case ecrit(conversation: Int, compte: Int, nom: String)
    /// Une demande est arrivée : la liste est à relire.
    case demande
    /// Le serveur ferme : session finie, ou messagerie éteinte.
    case fini

    private enum Cles: String, CodingKey { case type, message, conversation, user, up_to, name }

    public init(from decodeur: any Decoder) throws {
        let c = try decodeur.container(keyedBy: Cles.self)
        let type = try c.decode(String.self, forKey: .type)
        switch type {
        case "ready": self = .pret
        case "gone": self = .fini
        case "request": self = .demande
        case "message": self = .message(try c.decode(Message.self, forKey: .message))
        case "conversation": self = .conversation(try c.decode(Int.self, forKey: .conversation))
        case "read":
            self = .lu(conversation: try c.decode(Int.self, forKey: .conversation), compte: try c.decode(Int.self, forKey: .user),
                       jusqua: try c.decode(Int.self, forKey: .up_to))
        case "typing":
            self = .ecrit(conversation: try c.decode(Int.self, forKey: .conversation), compte: try c.decode(Int.self, forKey: .user),
                          nom: try c.decode(String.self, forKey: .name))
        default:
            throw DecodingError.dataCorruptedError(forKey: .type, in: c, debugDescription: "événement inconnu")
        }
    }
}

extension Note {
    /// La note vue comme une ligne de liste : pour l'ouvrir depuis un lien.
    public var resume: ResumeNote {
        ResumeNote(id: id, title: title, space: space, pinned: pinned, tags: tags, excerpt: "", updated_at: updated_at)
    }
}
