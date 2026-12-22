// Fichiers et dossiers : `GET /files`, `GET /folders`, `GET /trash` (src/api/contenu.rs).

import Foundation

public struct Fichier: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var name: String
    public var mime: String
    public var size: Int
    /// Vide pour un fichier de Temporaire.
    public var space: String
    public var folder: Int?
    public var tags: [String]
    public var temporary: Bool
    public var expires_at: Horodatage?
    public var created_at: Horodatage
    public var updated_at: Horodatage
}

extension Fichier {
    /// Celui que le serveur sait changer en note (`src/files/en_note.rs`) : le type et l'extension.
    public var estMarkdown: Bool {
        mime == "text/markdown" && [".md", ".markdown"].contains(NomsFichiers.decouper(name).extension.lowercased())
    }
}

/// `POST /files/{id}/note` : la note, au même endroit que le fichier, qui part dans la corbeille. Rejouée, la même note.
public struct NoteDuFichier: Codable, Sendable {
    public let note: Note
    public let corbeille_jours: Int
    public let deja_fait: Bool
}

extension ClientAPI {
    public func enNote(fichier id: Int) async throws -> NoteDuFichier {
        let (code, octets) = try await envoyerOctets(.post, "/files/\(id)/note", [:], Data("{}".utf8), type: "application/json")
        guard (200..<300).contains(code) else {
            // Utilisé ailleurs : le serveur dit où, et quoi faire. `conflit` perdrait sa phrase.
            if code == 409, let refus = try? JSONDecoder().decode(CorpsErreur.self, from: octets) {
                throw ErreurSurvol.refus(code: code, message: refus.error)
            }
            throw Self.erreur(code, octets)
        }
        guard let fait = try? JSONDecoder().decode(NoteDuFichier.self, from: octets) else { throw ErreurSurvol.illisible }
        return fait
    }
}

public struct Dossier: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var name: String
    public var space: String
    /// Dossier qui le contient ; absent à la racine de l'espace.
    public var parent: Int?
}

public struct ElementCorbeille: Codable, Sendable, Hashable {
    /// `note`, `fichier`, `dossier` ou `espace`.
    public let kind: String
    public let id: Int
    public var name: String
    public var origin: String
    public var deleted_by: String
    public var via: String
    public var deleted_at: Horodatage
    /// Ce qu'un dossier a emporté ; absent sinon.
    public var contents: String?
}

/// `GET /files/stockage` : **route à ajouter** (lot S2, voir le rapport du lot F). Octets utilisés (hors Temporaire,
/// corbeille comprise), plafond du compte, taille maximale d'un fichier. Sans la route, l'app n'affiche pas de jauge
/// et laisse le serveur refuser (413, message en français).
public struct Stockage: Codable, Sendable, Hashable {
    public var used: Int
    public var cap: Int
    public var max_upload: Int

    public init(used: Int, cap: Int, max_upload: Int) {
        self.used = used
        self.cap = cap
        self.max_upload = max_upload
    }
}

/// `POST /files/uploads` : ouvre un envoi dans un espace ou un dossier (le dossier donne l'espace).
public struct NouvelEnvoi: Encodable, Sendable, Equatable {
    public var name: String
    public var size: Int
    public var space: String?
    public var folder: Int?

    public init(name: String, size: Int, space: String? = nil, folder: Int? = nil) {
        self.name = name
        self.size = size
        self.space = space
        self.folder = folder
    }
}

/// Réponse de `POST /files/uploads` (201).
public struct EnvoiOuvert: Codable, Sendable, Equatable {
    public var upload: String
    /// Taille maximale d'un morceau, en octets.
    public var chunk_max: Int

    public init(upload: String, chunk_max: Int) {
        self.upload = upload
        self.chunk_max = chunk_max
    }
}

/// `POST /folders` : dans un dossier (`parent`, qui donne l'espace) ou à la racine d'un espace (`space`).
public struct NouveauDossier: Encodable, Sendable, Equatable {
    public var name: String
    public var space: String?
    public var parent: Int?

    public init(name: String, space: String? = nil, parent: Int? = nil) {
        self.name = name
        self.space = space
        self.parent = parent
    }
}

/// `PATCH /files/{id}` : renomme (l'extension ne change jamais) ou déplace. `folder: .nul` : la racine de l'espace.
/// Un autre espace sans dossier précisé : sa racine.
public struct ModifFichier: Encodable, Sendable {
    public var name: String?
    public var space: String?
    public var folder: Champ<Int> = .inchange

    public init(name: String? = nil, space: String? = nil, folder: Champ<Int> = .inchange) {
        self.name = name
        self.space = space
        self.folder = folder
    }

    private enum CodingKeys: String, CodingKey { case name, space, folder }

    public func encode(to encodeur: any Encoder) throws {
        var c = encodeur.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(name, forKey: .name)
        try c.encodeIfPresent(space, forKey: .space)
        switch folder {
        case .inchange: break
        case .valeur(let id): try c.encode(id, forKey: .folder)
        case .nul: try c.encodeNil(forKey: .folder)
        }
    }
}

/// `PATCH /folders/{id}` : renomme ou déplace avec tout son contenu. `parent: .nul` : la racine de l'espace.
public struct ModifDossier: Encodable, Sendable {
    public var name: String?
    public var space: String?
    public var parent: Champ<Int> = .inchange

    public init(name: String? = nil, space: String? = nil, parent: Champ<Int> = .inchange) {
        self.name = name
        self.space = space
        self.parent = parent
    }

    private enum CodingKeys: String, CodingKey { case name, space, parent }

    public func encode(to encodeur: any Encoder) throws {
        var c = encodeur.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(name, forKey: .name)
        try c.encodeIfPresent(space, forKey: .space)
        switch parent {
        case .inchange: break
        case .valeur(let id): try c.encode(id, forKey: .parent)
        case .nul: try c.encodeNil(forKey: .parent)
        }
    }
}
