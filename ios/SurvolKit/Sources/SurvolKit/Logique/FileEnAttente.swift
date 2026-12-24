// Ce que la personne a fait sans réseau, gardé sur l'iPhone jusqu'à la réponse du serveur : un fichier par élément.

import Foundation

public protocol EnAttente: Codable, Sendable, Equatable {
    /// Le compte qui l'a fait : jamais envoyé depuis un autre.
    var compte: Int { get }
    /// Le nom du fichier, unique dans le dossier.
    var nom: String { get }
}

/// Le dossier survit à une session expirée, pas à « Se déconnecter ». D'autres fichiers peuvent y vivre : ils sont ignorés.
public struct FileEnAttente<Element: EnAttente>: Sendable {
    public let dossier: URL

    public init(dossier: URL) { self.dossier = dossier }

    private func fichier(_ e: Element) -> URL { dossier.appendingPathComponent("\(e.nom).json") }

    public func garder(_ e: Element) throws {
        if !FileManager.default.fileExists(atPath: dossier.path) {
            try FileManager.default.createDirectory(at: dossier, withIntermediateDirectories: true)
            // Hors de la sauvegarde iCloud, comme le cache et les brouillons.
            var url = dossier
            var valeurs = URLResourceValues()
            valeurs.isExcludedFromBackup = true
            try url.setResourceValues(valeurs)
        }
        try JSONEncoder().encode(e).write(to: fichier(e), options: Cache.options)
    }

    public func existe(_ e: Element) -> Bool { FileManager.default.fileExists(atPath: fichier(e).path) }

    /// Lui, au contenu près : une nouvelle réponse à la même fiche porte le même nom de fichier.
    public func contient(_ e: Element) -> Bool { Self.lire(fichier(e)) == e }

    public func oublier(_ e: Element) { try? FileManager.default.removeItem(at: fichier(e)) }

    /// Oublie seulement ce qui vient de partir : un élément plus récent a pu prendre sa place pendant l'envoi.
    public func oublierSiPareil(_ e: Element) { if contient(e) { oublier(e) } }

    public func toutes(compte: Int) -> [Element] {
        let fichiers = (try? FileManager.default.contentsOfDirectory(at: dossier, includingPropertiesForKeys: nil)) ?? []
        return fichiers.compactMap(Self.lire).filter { $0.compte == compte }.sorted { $0.nom < $1.nom }
    }

    private static func lire(_ fichier: URL) -> Element? {
        (try? Data(contentsOf: fichier)).flatMap { try? JSONDecoder().decode(Element.self, from: $0) }
    }

    public func effacerTout() { try? FileManager.default.removeItem(at: dossier) }
}
