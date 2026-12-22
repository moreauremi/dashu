// Les fichiers de l'utilisateur posés sur le téléphone : ceux qu'il ouvre (`ouverts/`) et ceux qu'il envoie (`envois/`).
// Les envois vivent à côté des brouillons, que seul « Se déconnecter » efface. Les fichiers ouverts vivent
// **dans le dossier du cache du compte** : `Cache.effacer()` (déconnexion, `invalid_grant`, 30 jours sans contact)
// les emporte avec lui. Protection `completeUnlessOpen`, hors sauvegarde iCloud (exigence 13) ; les fichiers ouverts
// sont en plus effacés à chaque lancement (exigence des fichiers, Yasmine).

import Foundation

public struct FichiersLocaux: Sendable {
    /// Le dossier du cache du compte (`ClientAPI.dossierDuCache`).
    public let cache: URL

    public init(cache: URL) { self.cache = cache }

    public var ouverts: URL { cache.appendingPathComponent("ouverts", isDirectory: true) }
    public var envois: URL { cache.appendingPathComponent("envois", isDirectory: true) }

    /// Le fichier ouvert d'un fichier du serveur : `ouverts/<id>-<modifié>/<nom sûr>`. Le nom du serveur est une donnée :
    /// il ne sort jamais du dossier.
    public func destination(id: Int, modifie: Int, nom: String) -> URL {
        ouverts.appendingPathComponent("\(id)-\(modifie)", isDirectory: true)
            .appendingPathComponent(NomsFichiers.nomLocal(nom), isDirectory: false)
    }

    /// Efface les fichiers ouverts. À appeler une fois par lancement, avant d'en ouvrir un.
    public func purgerOuverts() {
        try? FileManager.default.removeItem(at: ouverts)
    }

    /// Crée le dossier d'un fichier (et les dossiers au-dessus), protégés et hors sauvegarde.
    public func preparer(_ dossier: URL) throws {
        let fm = FileManager.default
        // On part de ce qui existe déjà : l'attribut se pose sur chaque dossier que l'on crée.
        var aCreer: [URL] = []
        var courant = dossier
        while !fm.fileExists(atPath: courant.path), courant.path.hasPrefix(cache.path) {
            aCreer.insert(courant, at: 0)
            courant = courant.deletingLastPathComponent()
        }
        for d in aCreer {
            #if os(iOS)
            try fm.createDirectory(at: d, withIntermediateDirectories: true, attributes: [.protectionKey: FileProtectionType.completeUnlessOpen])
            #else
            try fm.createDirectory(at: d, withIntermediateDirectories: true)
            #endif
            var url = d
            var valeurs = URLResourceValues()
            valeurs.isExcludedFromBackup = true
            try url.setResourceValues(valeurs)
        }
    }

    /// Protège un fichier qu'on vient d'écrire ou de recevoir (l'écriture atomique de `Cache` le fait pour ses fichiers ;
    /// un fichier déplacé depuis un téléchargement garde la protection du dossier d'où il vient).
    public func proteger(_ fichier: URL) {
        #if os(iOS)
        try? FileManager.default.setAttributes([.protectionKey: FileProtectionType.completeUnlessOpen], ofItemAtPath: fichier.path)
        #endif
        var url = fichier
        var valeurs = URLResourceValues()
        valeurs.isExcludedFromBackup = true
        try? url.setResourceValues(valeurs)
    }
}
