// Les envois en cours ou en attente, gardés dans un fichier : après une coupure ou un redémarrage, l'app les reprend là
// où le serveur en est (il garde un envoi 24 heures). Le contenu à envoyer est copié dans `envois/` : la copie du
// sélecteur de Photos ou de Fichiers n'est pas à nous et peut disparaître.

import Foundation

/// La note qui attend cette photo, et la taille de l'image, droite, en pixels.
public struct PlaceDansNote: Codable, Sendable, Equatable {
    public let note: Int
    public let largeur: Int
    public let hauteur: Int

    public init(note: Int, largeur: Int, hauteur: Int) {
        self.note = note
        self.largeur = largeur
        self.hauteur = hauteur
    }
}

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
    /// Le dernier morceau est parti : si le serveur ne connaît plus l'envoi, il a sans doute rangé le fichier.
    public var fini: Bool?
    /// Celui qui l'a choisi : jamais envoyé depuis un autre compte.
    public var compte: Int?
    public var place: PlaceDansNote?
    /// Arrivé au serveur, sous ce numéro : il ne reste qu'à le poser dans sa note.
    public var fichier: Int?

    public init(id: UUID = UUID(), nom: String, taille: Int, espace: String?, dossier: Int?, local: String, upload: String? = nil,
                compte: Int? = nil, place: PlaceDansNote? = nil) {
        self.id = id
        self.nom = nom
        self.taille = taille
        self.espace = espace
        self.dossier = dossier
        self.local = local
        self.upload = upload
        self.compte = compte
        self.place = place
    }
}

public struct JournalEnvois: Sendable {
    private let fichiers: FichiersLocaux

    public init(fichiers: FichiersLocaux) { self.fichiers = fichiers }

    private var journal: URL { fichiers.envois.appendingPathComponent("journal.json") }

    public func fichier(de envoi: EnvoiEnAttente) -> URL {
        fichiers.envois.appendingPathComponent(envoi.local, isDirectory: false)
    }

    /// Tous comptes confondus. Lève si le journal existe sans pouvoir se lire (iPhone verrouillé) : ce n'est pas un journal vide, et rien ne doit
    /// s'écrire par-dessus.
    private func lire() throws -> [EnvoiEnAttente] {
        guard FileManager.default.fileExists(atPath: journal.path) else { return [] }
        let octets = try Data(contentsOf: journal)
        // Écrit d'un bloc, il n'est jamais à moitié là ; s'il était abîmé, le garder bloquerait tout nouvel envoi.
        return (try? JSONDecoder().decode([EnvoiEnAttente].self, from: octets)) ?? []
    }

    /// Ceux de ce compte qui restent à envoyer, dans l'ordre. Un envoi dont la copie a disparu est écarté, sauf une photo déjà arrivée.
    public func lister(compte: Int) throws -> [EnvoiEnAttente] {
        try lire().filter { $0.compte == compte && ($0.fichier != nil || FileManager.default.fileExists(atPath: fichier(de: $0).path)) }
    }

    private func ecrire(_ liste: [EnvoiEnAttente]) throws {
        try fichiers.preparer(fichiers.envois)
        try JSONEncoder().encode(liste).write(to: journal, options: Cache.options)
    }

    /// Version 5 : la file vivait dans le cache du compte, vidé à chaque changement de compte ; ce qu'on y trouve est donc à
    /// `compte`. Le journal d'abord, les copies ensuite : tuée entre les deux, l'app finit au lancement suivant.
    public func reprendre(_ ancien: FichiersLocaux, compte: Int) {
        let fm = FileManager.default
        let avant = JournalEnvois(fichiers: ancien)
        guard ancien.envois != fichiers.envois, fm.fileExists(atPath: avant.journal.path),
              let vieux = try? avant.lire(), let connus = try? lire() else { return }
        let nouveaux = vieux.filter { v in !connus.contains { $0.id == v.id } }.map { v -> EnvoiEnAttente in
            var v = v
            v.compte = compte
            return v
        }
        guard (try? ecrire(connus + nouveaux)) != nil else { return }
        for v in vieux { try? fm.moveItem(at: avant.fichier(de: v), to: fichier(de: v)) }
        // Une copie qui n'a pas pu bouger garde l'ancien dossier.
        if !vieux.contains(where: { fm.fileExists(atPath: avant.fichier(de: $0).path) }) { try? fm.removeItem(at: ancien.envois) }
    }

    /// Range une copie du contenu dans `envois/` et rend l'envoi à ajouter au journal. `source` est copiée (pas déplacée) :
    /// l'appelant efface la sienne. Le nom est celui que verra le serveur (`NomsFichiers.nettoye`).
    public func ajouter(copiant source: URL, nom: String, espace: String?, dossier: Int?, compte: Int,
                        place: PlaceDansNote? = nil) throws -> EnvoiEnAttente {
        let avant = try lire()
        try fichiers.preparer(fichiers.envois)
        let id = UUID()
        let local = id.uuidString
        let destination = fichiers.envois.appendingPathComponent(local, isDirectory: false)
        try FileManager.default.copyItem(at: source, to: destination)
        fichiers.proteger(destination)
        let taille = try destination.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
        let envoi = EnvoiEnAttente(id: id, nom: NomsFichiers.nettoye(nom), taille: taille, espace: espace, dossier: dossier, local: local,
                                   compte: compte, place: place)
        try ecrire(avant + [envoi])
        return envoi
    }

    /// L'envoi est fini ou abandonné : sa copie et sa ligne partent.
    public func retirer(_ envoi: EnvoiEnAttente) {
        try? FileManager.default.removeItem(at: fichier(de: envoi))
        changer(envoi) { $0.remove(at: $1) }
    }

    /// La photo d'une note est arrivée : sa copie part, sa ligne reste jusqu'à ce que la note l'ait.
    public func noterFichier(_ numero: Int, pour envoi: EnvoiEnAttente) {
        if changer(envoi, { $0[$1].fichier = numero }) { try? FileManager.default.removeItem(at: fichier(de: envoi)) }
    }

    /// Note l'identifiant de l'envoi ouvert chez le serveur.
    public func noterUpload(_ upload: String, pour envoi: EnvoiEnAttente) {
        changer(envoi) { $0[$1].upload = upload }
    }

    /// Note que le dernier morceau est parti.
    public func noterFin(pour envoi: EnvoiEnAttente) {
        changer(envoi) { $0[$1].fini = true }
    }

    /// La personne a choisi de tout renvoyer.
    public func recommencer(_ envoi: EnvoiEnAttente) {
        changer(envoi) { liste, i in
            liste[i].fini = nil
            liste[i].upload = nil
        }
    }

    /// Faux si le journal ne se lit pas, ne s'écrit pas, ou n'a plus cette ligne : ce qu'une déconnexion a effacé ne revient pas.
    @discardableResult
    private func changer(_ envoi: EnvoiEnAttente, _ geste: (inout [EnvoiEnAttente], Int) -> Void) -> Bool {
        guard var liste = try? lire(), let i = liste.firstIndex(where: { $0.id == envoi.id }) else { return false }
        geste(&liste, i)
        return (try? ecrire(liste)) != nil
    }
}
