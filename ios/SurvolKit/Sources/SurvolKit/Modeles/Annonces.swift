// Les annonces de l'administrateur à tous les comptes : `GET /annonces`, `POST /annonces/{id}/lue` (src/annonces.rs,
// ARCHITECTURE.md § 6.1). Les lire vaut affichage : à ne demander que pour les montrer.

import Foundation

public struct Annonce: Codable, Sendable, Hashable, Identifiable {
    public let id: Int
    public var titre: String
    /// Du texte brut.
    public var texte: String
    /// Une page de Survol ou d'ailleurs.
    public var lien: String?
    /// Pas encore acquittée par « J'ai compris ».
    public var a_lire: Bool
}

public struct ListeAnnonces: Codable, Sendable, Hashable { public var annonces: [Annonce] }
