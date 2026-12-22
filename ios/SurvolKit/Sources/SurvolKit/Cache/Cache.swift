// Le cache : un fichier par réponse, dans `Application Support/cache-v1/<compte>/`.
// Écriture atomique, protection `completeUnlessOpen`, hors sauvegarde iCloud (exigence 13).
// Un fichier = une ligne d'en-tête JSON (`cle`, `date`), un saut de ligne, puis la réponse telle que le serveur l'a rendue.
// Changer de format : `cache-v2`, et on efface l'ancien.

import Foundation

public struct Cache: Sendable {
    public let dossier: URL

    /// `dossier` est celui du compte, par exemple `Cache.dossier(racine: applicationSupport, compte: "12")`.
    public init(dossier: URL) { self.dossier = dossier }

    public static func dossier(racine: URL, compte: String) -> URL {
        racine.appendingPathComponent("cache-v1", isDirectory: true).appendingPathComponent(compte, isDirectory: true)
    }

    private struct EnTete: Codable { let cle: String; let date: Double }

    private func fichier(_ cle: String) -> URL {
        // Nom lisible et borné ; l'en-tête garde la clé entière pour écarter une collision de hachage.
        let lisible = String(cle.unicodeScalars.prefix(40).map { c -> Character in
            (c.isASCII && CharacterSet.alphanumerics.contains(c)) ? Character(c) : "_"
        })
        return dossier.appendingPathComponent("\(lisible)-\(Self.hachage(cle)).json")
    }

    /// FNV-1a 64 bits : un nom de fichier, pas de la sécurité.
    static func hachage(_ texte: String) -> String {
        var h: UInt64 = 0xcbf2_9ce4_8422_2325
        for o in texte.utf8 { h = (h ^ UInt64(o)) &* 0x0000_0100_0000_01b3 }
        return String(h, radix: 16)
    }

    public func lire(cle: String) -> (octets: Data, date: Date)? {
        guard let tout = try? Data(contentsOf: fichier(cle)),
              let coupe = tout.firstIndex(of: 0x0A),
              let tete = try? JSONDecoder().decode(EnTete.self, from: Data(tout[tout.startIndex..<coupe])),
              tete.cle == cle
        else { return nil }
        return (Data(tout[(coupe + 1)...]), Date(timeIntervalSince1970: tete.date))
    }

    public func ecrire(_ octets: Data, cle: String, date: Date) throws {
        try preparerDossier()
        var contenu = try JSONEncoder().encode(EnTete(cle: cle, date: date.timeIntervalSince1970))
        contenu.append(0x0A)
        contenu.append(octets)
        try contenu.write(to: fichier(cle), options: Self.options)
    }

    public func supprimer(cle: String) {
        try? FileManager.default.removeItem(at: fichier(cle))
    }

    /// Efface tout le cache du compte (déconnexion, ou plus de contact depuis trop longtemps).
    public func effacer() throws {
        guard FileManager.default.fileExists(atPath: dossier.path) else { return }
        try FileManager.default.removeItem(at: dossier)
    }

    // MARK: Dernier contact réussi avec le serveur

    private var fichierContact: URL { dossier.appendingPathComponent("contact") }

    public func noterContact(_ date: Date) {
        try? preparerDossier()
        try? Data(String(date.timeIntervalSince1970).utf8).write(to: fichierContact, options: Self.options)
    }

    public var dernierContact: Date? {
        guard let d = try? Data(contentsOf: fichierContact), let t = Double(String(decoding: d, as: UTF8.self)) else { return nil }
        return Date(timeIntervalSince1970: t)
    }

    /// Sans contact réussi depuis `jours` jours, efface les copies. À appeler à l'ouverture. Rend vrai si tout a été effacé.
    @discardableResult
    public func effacerSiPerime(maintenant: Date, jours: Int = 30) -> Bool {
        guard let dernier = dernierContact, maintenant.timeIntervalSince(dernier) > Double(jours) * 86_400 else { return false }
        return (try? effacer()) != nil
    }

    // MARK: Fichiers

    private func preparerDossier() throws {
        let fm = FileManager.default
        guard !fm.fileExists(atPath: dossier.path) else { return }
        #if os(iOS)
        try fm.createDirectory(at: dossier, withIntermediateDirectories: true,
                               attributes: [.protectionKey: FileProtectionType.completeUnlessOpen])
        #else
        try fm.createDirectory(at: dossier, withIntermediateDirectories: true)
        #endif
        var url = dossier
        var valeurs = URLResourceValues()
        valeurs.isExcludedFromBackup = true
        try url.setResourceValues(valeurs)
    }

    #if os(iOS)
    static let options: Data.WritingOptions = [.atomic, .completeFileProtectionUnlessOpen]
    #else
    static let options: Data.WritingOptions = [.atomic]
    #endif
}
