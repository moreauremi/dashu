// Développement et tests seulement : la version livrée n'a ni faux serveur ni coffre en mémoire (ios.yml le contrôle).
#if DEBUG
// Les routes de fichiers du mode `-essai` : liste, dossiers, renommer, déplacer, supprimer, envoyer en morceaux.
// Mêmes refus et mêmes messages que le serveur pour ce que l'écran peut provoquer (nom pris, cinq niveaux, plafond).

import Foundation

struct EnvoiEssai {
    var nom: String
    var taille: Int
    var espace: String
    var dossier: Int?
    var recu = 0
}

extension Etat {
    /// 2 Gio de plafond, comme le serveur par défaut.
    static let plafondEssai = 2 * 1024 * 1024 * 1024

    private func json<T: Encodable>(_ v: T, _ code: Int = 200) throws -> (Int, Data) { (code, try JSONEncoder().encode(v)) }
    private func refus(_ code: Int, _ message: String) -> ErreurEssai { ErreurEssai(code: code, message: message) }

    private func stockage() -> Stockage {
        Stockage(used: fichiers.reduce(0) { $0 + $1.size }, cap: Self.plafondEssai, max_upload: Self.plafondEssai)
    }

    /// `nil` : la route n'est pas une route de fichiers.
    mutating func repondreFichiers(_ methode: String, _ seg: [String], _ query: [String: String], _ corps: [String: Any],
                                   longueur: Int, maintenant: Date) throws -> (Int, Data)? {
        if methode == "POST", seg.count == 4, seg[0] == "trash", seg[3] == "restore", seg[1] != "note", let gardee = corbeille.removeValue(forKey: "\(seg[1])-\(seg[2])") {
            fichiers += gardee.fichiers
            dossiers += gardee.dossiers
            return (200, Data("{}".utf8))
        }
        guard let tete = seg.first, tete == "files" || tete == "folders" else { return nil }
        let id = seg.count > 1 ? Int(seg[1]) : nil
        let horodatage = Horodatage(date: maintenant)

        switch (methode, tete, seg.count) {
        case ("GET", "files", 1):
            var liste = fichiers.filter { !$0.temporary }
            if let e = query["space"], !e.isEmpty { liste = liste.filter { $0.space == e } }
            if let d = query["folder"].flatMap(Int.init) { liste = liste.filter { $0.folder == d } }
            if let q = query["q"], !q.isEmpty {
                liste = liste.filter { $0.name.range(of: q, options: [.caseInsensitive, .diacriticInsensitive]) != nil }
            }
            let limite = min(200, max(1, query["limit"].flatMap(Int.init) ?? 50))
            liste.sort { ($0.updated_at.instant, $0.id) > ($1.updated_at.instant, $1.id) }
            return try json(Array(liste.prefix(limite)))
        case ("GET", "files", 2) where seg[1] == "stockage":
            return try json(stockage())
        case ("GET", "files", 2):
            guard let id, let f = fichiers.first(where: { $0.id == id }) else { throw refus(404, "fichier introuvable") }
            return try json(f)
        case ("PATCH", "files", 2):
            guard let id, let i = fichiers.firstIndex(where: { $0.id == id }) else { throw refus(404, "fichier introuvable") }
            if let espace = corps["space"] as? String {
                guard espaceConnu(espace) else { throw refus(404, "espace introuvable") }
                fichiers[i].space = espace
                fichiers[i].folder = nil
            }
            if corps.keys.contains("folder") {
                if let d = corps["folder"] as? Int {
                    guard let dossier = dossiers.first(where: { $0.id == d }) else { throw refus(404, "dossier introuvable") }
                    fichiers[i].space = dossier.space
                    fichiers[i].folder = d
                } else {
                    fichiers[i].folder = nil
                }
            }
            if let saisi = corps["name"] as? String {
                guard let nom = NomsFichiers.renomme(ancien: fichiers[i].name, saisi: saisi) else { throw refus(400, "name ne peut pas être vide") }
                fichiers[i].name = nom
            }
            fichiers[i].updated_at = horodatage
            return try json(fichiers[i])
        case ("POST", "files", 3) where seg[2] == "note":
            guard let id, let f = fichiers.first(where: { $0.id == id }) else { throw refus(404, "fichier introuvable") }
            guard f.estMarkdown else { throw refus(400, "Seul un fichier Markdown (.md) peut devenir une note.") }
            let note = Note(id: (notes.keys.max() ?? 0) + (resumes.map(\.id).max() ?? 0) + 1, title: NomsFichiers.decouper(f.name).base,
                            body_md: "Fichier d'essai : \(f.name)", space: f.space, pinned: false, tags: [], created_at: horodatage,
                            updated_at: horodatage, revision: 1, folder: f.folder)
            notes[note.id] = note
            resumes.insert(note.resume, at: 0)
            corbeille["fichier-\(id)"] = ([f], [], horodatage)
            fichiers.removeAll { $0.id == id }
            return try json(NoteDuFichier(note: note, corbeille_jours: 30, deja_fait: false), 201)
        case ("DELETE", "files", 2):
            guard let id, fichiers.contains(where: { $0.id == id }) else { throw refus(404, "fichier introuvable") }
            corbeille["fichier-\(id)"] = (fichiers.filter { $0.id == id }, [], horodatage)
            fichiers.removeAll { $0.id == id }
            return (204, Data())

        case ("POST", "files", 2) where seg[1] == "uploads":
            guard let nom = corps["name"] as? String, let taille = corps["size"] as? Int else { throw refus(400, "name et size sont obligatoires") }
            let dossier = corps["folder"] as? Int
            let espaceDuDossier = dossier.flatMap { d in dossiers.first(where: { $0.id == d })?.space }
            guard let espace = espaceDuDossier ?? (corps["space"] as? String), espaceConnu(espace) else { throw refus(400, "space ou folder est obligatoire (ou temporary: true)") }
            let s = stockage()
            if taille > s.max_upload { throw refus(413, "Fichier trop volumineux : 2 Go au plus.") }
            if s.used + taille > s.cap { throw refus(413, "Espace plein : \(s.used) octets utilisés sur \(s.cap).") }
            let envoi = "essai\(envois.count + 1)x\(fichiers.count)"
            envois[envoi] = EnvoiEssai(nom: NomsFichiers.nettoye(nom), taille: taille, espace: espace, dossier: dossier)
            return try json(EnvoiOuvert(upload: envoi, chunk_max: 64 * 1024 * 1024), 201)
        case ("PUT", "files", 3) where seg[1] == "uploads":
            guard var envoi = envois[seg[2]] else { throw refus(404, "introuvable") }
            let offset = query["offset"].flatMap(Int.init) ?? -1
            if offset != envoi.recu {
                return (409, try JSONSerialization.data(withJSONObject: ["error": "ce n'est pas le morceau attendu : reprends à received", "received": envoi.recu]))
            }
            envoi.recu += longueur
            if envoi.recu < envoi.taille {
                envois[seg[2]] = envoi
                return (200, try JSONSerialization.data(withJSONObject: ["received": envoi.recu]))
            }
            envois[seg[2]] = nil
            let f = Fichier(id: (fichiers.map(\.id).max() ?? 0) + 1, name: envoi.nom, mime: Self.mimeEssai(envoi.nom), size: envoi.taille,
                            space: envoi.espace, folder: envoi.dossier, tags: [], temporary: false, expires_at: nil,
                            created_at: horodatage, updated_at: horodatage)
            fichiers.append(f)
            return try json(f, 201)

        case ("GET", "folders", 1):
            let espace = query["space"] ?? ""
            return try json(espace.isEmpty ? dossiers : dossiers.filter { $0.space == espace })
        case ("POST", "folders", 1):
            let arbre = ArbreFichiers(dossiers: dossiers)
            let parent = corps["parent"] as? Int
            let espace = parent.flatMap { arbre.dossier($0)?.space } ?? (corps["space"] as? String) ?? ""
            guard espaceConnu(espace) else { throw refus(400, "space ou parent est obligatoire") }
            guard let nom = ArbreFichiers.nomPropre(corps["name"] as? String ?? "") else { throw refus(400, "Donne un nom au dossier.") }
            guard arbre.peutCreer(dans: parent) else {
                throw refus(400, "Cinq niveaux de dossiers au plus : pas de dossier dans « \(parent.flatMap { arbre.dossier($0)?.name } ?? espace) ».")
            }
            guard !arbre.nomPris(nom, parent: parent, espace: espace) else { throw refus(400, "Un dossier « \(nom) » existe déjà ici.") }
            let d = Dossier(id: (dossiers.map(\.id).max() ?? 0) + 1, name: nom, space: espace, parent: parent)
            dossiers.append(d)
            return try json(d, 201)
        case ("PATCH", "folders", 2):
            let arbre = ArbreFichiers(dossiers: dossiers)
            guard let id, let i = dossiers.firstIndex(where: { $0.id == id }) else { throw refus(404, "dossier introuvable") }
            var cible = dossiers[i]
            if let e = corps["space"] as? String {
                guard espaceConnu(e) else { throw refus(404, "espace introuvable") }
                cible.space = e
                cible.parent = nil
            }
            if corps.keys.contains("parent") { cible.parent = corps["parent"] as? Int }
            if cible.parent != dossiers[i].parent || cible.space != dossiers[i].space {
                if let p = cible.parent { guard let parent = arbre.dossier(p) else { throw refus(404, "dossier introuvable") }; cible.space = parent.space }
                guard arbre.peutDeplacer(id, vers: cible.parent) else { throw refus(400, "Ce dossier ne peut pas aller là : cinq niveaux au plus, jamais dans lui-même.") }
            }
            if let saisi = corps["name"] as? String {
                guard let nom = ArbreFichiers.nomPropre(saisi) else { throw refus(400, "Donne un nom au dossier.") }
                cible.name = nom
            }
            guard !arbre.nomPris(cible.name, parent: cible.parent, espace: cible.space, sauf: id) else {
                throw refus(400, "Un dossier « \(cible.name) » existe déjà ici.")
            }
            let anciensEnfants = arbre.descendants(de: id)
            dossiers[i] = cible
            // L'espace d'un dossier emporte son contenu.
            for k in dossiers.indices where anciensEnfants.contains(dossiers[k].id) { dossiers[k].space = cible.space }
            for k in fichiers.indices where fichiers[k].folder == id || fichiers[k].folder.map(anciensEnfants.contains) == true { fichiers[k].space = cible.space }
            return try json(cible)
        case ("DELETE", "folders", 2):
            guard let id, dossiers.contains(where: { $0.id == id }) else { throw refus(404, "dossier introuvable") }
            let tous = ArbreFichiers(dossiers: dossiers).descendants(de: id).union([id])
            corbeille["dossier-\(id)"] = (fichiers.filter { $0.folder.map(tous.contains) == true }, dossiers.filter { tous.contains($0.id) }, horodatage)
            dossiers.removeAll { tous.contains($0.id) }
            fichiers.removeAll { $0.folder.map(tous.contains) == true }
            return (204, Data())
        default:
            return nil
        }
    }

    private func espaceConnu(_ slug: String) -> Bool {
        guard let d = fixes["/spaces"], let liste = try? JSONDecoder().decode([Espace].self, from: d) else { return false }
        return liste.contains { $0.slug == slug }
    }

    static func mimeEssai(_ nom: String) -> String {
        switch NomsFichiers.decouper(nom).extension.lowercased() {
        case ".pdf": "application/pdf"
        case ".png": "image/png"
        case ".jpg", ".jpeg": "image/jpeg"
        case ".heic": "image/heic"
        case ".txt": "text/plain"
        case ".md": "text/markdown"
        case ".mp4": "video/mp4"
        case ".mov": "video/quicktime"
        default: "application/octet-stream"
        }
    }
}
#endif
