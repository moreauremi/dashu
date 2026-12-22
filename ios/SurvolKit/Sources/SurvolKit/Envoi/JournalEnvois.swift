// Les envois en cours ou en attente, gardés dans un fichier : après une coupure ou un redémarrage, l'app les reprend là
// où le serveur en est (il garde un envoi 24 heures). Le contenu à envoyer est copié dans `envois/` : la copie du
// sélecteur de Photos ou de Fichiers n'est pas à nous et peut disparaître.

import Foundation

public struct EnvoiEnAttente: Codable, Sendable, Identifiable, Equatable {
    public let id: UUID
    public var nom: String
    public var taille: Int
    public var espace: String?
    public var dossier: Int?
    /// Le nom du fichier dans `envois/` (pas un chemin : le dossier de l'app change à chaque installation).
    public var local: String
    /// L'envoi ouvert chez le serveur, une fois ouvert.
    public var upload: String?

    public init(id: UUID = UUID(), nom: String, taille: Int, espace: String?, dossier: Int?, local: String, upload: String? = nil) {
        self.id = id
        self.nom = nom
        self.taille = taille
        self.espace = espace
        self.dossier = dossier
        self.local = local
        self.upload = upload
    }
}

public struct JournalEnvois: Sendable {
    private let fichiers: FichiersLocaux

    public init(fichiers: FichiersLocaux) { self.fichiers = fichiers }

    private var journal: URL { fichiers.envois.appendingPathComponent("journal.json") }

    public func fichier(de envoi: EnvoiEnAttente) -> URL {
        fichiers.envois.appendingPathComponent(envoi.local, isDirectory: false)
    }

    /// Ceux qui restent à envoyer, dans l'ordre. Un envoi dont la copie a disparu est écarté.
    public func lister() -> [EnvoiEnAttente] {
        guard let d = try? Data(contentsOf: journal), let liste = try? JSONDecoder().decode([EnvoiEnAttente].self, from: d) else { return [] }
        return liste.filter { FileManager.default.fileExists(atPath: fichier(de: $0).path) }
    }

    public func ecrire(_ liste: [EnvoiEnAttente]) throws {
        try fichiers.preparer(fichiers.envois)
        try JSONEncoder().encode(liste).write(to: journal, options: Cache.options)
    }

    /// Range une copie du contenu dans `envois/` et rend l'envoi à ajouter au journal. `source` est copiée (pas déplacée) :
    /// l'appelant efface la sienne. Le nom est celui que verra le serveur (`NomsFichiers.nettoye`).
    public func ajouter(copiant source: URL, nom: String, espace: String?, dossier: Int?) throws -> EnvoiEnAttente {
        try fichiers.preparer(fichiers.envois)
        let id = UUID()
        let local = id.uuidString
        let destination = fichiers.envois.appendingPathComponent(local, isDirectory: false)
        try FileManager.default.copyItem(at: source, to: destination)
        fichiers.proteger(destination)
        let taille = try destination.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
        let envoi = EnvoiEnAttente(id: id, nom: NomsFichiers.nettoye(nom), taille: taille, espace: espace, dossier: dossier, local: local)
        try ecrire(lister() + [envoi])
        return envoi
    }

    /// L'envoi est fini ou abandonné : sa copie et sa ligne partent.
    public func retirer(_ envoi: EnvoiEnAttente) {
        try? FileManager.default.removeItem(at: fichier(de: envoi))
        try? ecrire(lister().filter { $0.id != envoi.id })
    }

    /// Note l'identifiant de l'envoi ouvert chez le serveur.
    public func noterUpload(_ upload: String, pour envoi: EnvoiEnAttente) {
        var liste = lister()
        guard let i = liste.firstIndex(where: { $0.id == envoi.id }) else { return }
        liste[i].upload = upload
        try? ecrire(liste)
    }
}
