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
