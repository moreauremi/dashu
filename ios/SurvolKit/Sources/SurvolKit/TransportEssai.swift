// Développement et tests seulement : la version livrée n'a ni faux serveur ni coffre en mémoire (ios.yml le contrôle).
#if DEBUG
// Le transport du mode `-essai` (Debug seulement) : sert les JSON de `Essai/`, sans serveur ni compte.
// Règles : `Essai/index.json`. Les jours et instants des fichiers sont décalés, heure locale de Paris conservée :
// de jours entiers pour que le « jour de référence » devienne aujourd'hui (tâches, notes), de semaines entières
// pour l'agenda (un cours du mercredi reste un mercredi). Les écritures répondent dans la forme de l'élément
// et **restent en mémoire** : l'app d'essai est utilisable, jusqu'à son redémarrage.

import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

public actor TransportEssai: Transport {
    private let dossier: URL
    private let maintenant: @Sendable () -> Date
    private var etat: Etat?
    private let debut = Date()

    /// `dossier` : celui des JSON ; par défaut, `Essai/` du paquet.
    public init(dossier: URL? = nil, maintenant: @escaping @Sendable () -> Date = { Date() }) {
        self.dossier = dossier ?? Bundle.module.url(forResource: "Essai", withExtension: nil) ?? URL(fileURLWithPath: "/nonexistent")
        self.maintenant = maintenant
    }

    // MARK: Transport

    public func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        guard let url = r.url else { throw URLError(.badURL) }
        let methode = r.httpMethod ?? "GET"
        var chemin = url.path
        if chemin.hasPrefix("/api/app/v1") { chemin.removeFirst("/api/app/v1".count) }
        let query = Self.parametres(url)
        let corps = r.httpBody.flatMap { try? JSONSerialization.jsonObject(with: $0) } as? [String: Any] ?? [:]
        let longueur = r.httpBody?.count ?? 0

        // `-essai-hors-ligne` : le réseau tombe au bout de dix secondes ; l'app ne montre plus que sa copie.
        if CommandLine.arguments.contains("-essai-hors-ligne"), Date().timeIntervalSince(debut) > 10 { throw URLError(.notConnectedToInternet) }
        if CommandLine.arguments.contains("-essai-ancien-serveur"), Self.recentes.contains(where: { chemin.hasPrefix($0) }) {
            return (Data(), Self.reponse(url, 404))
        }
        // `-essai-envoi-lent` : chaque morceau met cinq secondes, le temps de changer d'écran.
        if CommandLine.arguments.contains("-essai-envoi-lent"), methode == "PUT", chemin.contains("/uploads/") { try await Task.sleep(for: .seconds(5)) }
        do {
            if etat == nil { etat = try Etat(dossier: dossier, maintenant: maintenant()) }
            let (code, octets) = try etat!.repondre(methode, chemin, query, corps, longueur: longueur, maintenant: maintenant())
            return (octets, Self.reponse(url, code))
        } catch let e as ErreurEssai {
            return (Self.erreur(e.message), Self.reponse(url, e.code))
        }
    }

    /// `-essai-ancien-serveur` : ces routes répondent 404, sans texte, comme un serveur d'avant elles.
    private static let recentes = ["/compte", "/appareils", "/revisions", "/minuteur", "/candidatures", "/messaging"]

    private static func reponse(_ url: URL, _ code: Int) -> HTTPURLResponse {
        HTTPURLResponse(url: url, statusCode: code, httpVersion: "HTTP/1.1", headerFields: ["Content-Type": "application/json"])!
    }

    static func erreur(_ message: String) -> Data {
        (try? JSONSerialization.data(withJSONObject: ["error": message])) ?? Data()
    }

    private static func parametres(_ url: URL) -> [String: String] {
        var p: [String: String] = [:]
        for morceau in (url.query ?? "").split(separator: "&") {
            let kv = morceau.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
            guard let k = kv.first else { continue }
            p[String(k).removingPercentEncoding ?? String(k)] = kv.count > 1 ? (String(kv[1]).removingPercentEncoding ?? String(kv[1])) : ""
        }
        return p
    }
}

struct ErreurEssai: Error {
    let code: Int
    let message: String
}

/// Les données d'essai vivantes : lues une fois, décalées, puis modifiées par les écritures.
struct Etat {
    var taches: [Tache]
    var resumes: [ResumeNote]
    var notes: [Int: Note]
    /// Les notes supprimées : « Annuler » les remet.
    private var notesSupprimees: [Int: (resume: ResumeNote, note: Note?, date: Horodatage)] = [:]
    var calendrier: [Evenement]
    var evenements: [Int: EvenementPerso]
    var reglages: Reglages
    let photo: Data?
    var candidatures: [Candidature]
    var fichiers: [Fichier]
    var dossiers: [Dossier]
    /// Envois ouverts : identifiant, fichier à créer, octets reçus.
    var envois: [String: EnvoiEssai] = [:]
    /// Clé d'envoi d'une tâche, et la tâche qu'elle a créée.
    var cles: [String: Int] = [:]
    var clesDeNotes: [String: Int] = [:]
    /// Fichiers et dossiers supprimés, par `genre-numéro` : « Annuler » les remet.
    var corbeille: [String: (fichiers: [Fichier], dossiers: [Dossier], date: Horodatage)] = [:]
    var compte = CompteEssai()
    var fixes: [String: Data] // spaces, moi, dashboard_perso : décalés ; seul moi change (modules)
    var modules: ModulesEssai
    var messagerie = EssaiMessagerie()
    var tableaux = TableauxEssai()

    private static var encodeur: JSONEncoder { JSONEncoder() }

    init(dossier: URL, maintenant: Date) throws {
        let index = try Self.json(dossier.appendingPathComponent("index.json")) as? [String: Any] ?? [:]
        guard let ref = (index["jour_reference"] as? String).flatMap(Jour.init) else { throw ErreurEssai(code: 500, message: "essai : index.json sans jour_reference") }
        let aujourdhui = Paris.jour(maintenant)
        let decalage = ref.jours(jusqua: aujourdhui)
        // La semaine de référence devient celle d'aujourd'hui.
        let semaines = ref.lundi.jours(jusqua: aujourdhui.lundi)

        func lire<T: Decodable>(_ nom: String, _ type: T.Type, jours: Int? = nil) throws -> T {
            let brut = try Data(contentsOf: dossier.appendingPathComponent(nom))
            let decale = try Decalage.appliquer(brut, jours: jours ?? decalage)
            return try JSONDecoder().decode(T.self, from: decale)
        }
        func brut(_ nom: String) throws -> Data {
            try Decalage.appliquer(try Data(contentsOf: dossier.appendingPathComponent(nom)), jours: decalage)
        }

        taches = try lire("tasks.json", [Tache].self).map { tache in
            var tache = tache
            tache.repeat = tache.repeat.map { Decalage.repetition($0, decalage) }
            return tache
        }
        resumes = try lire("notes.json", [ResumeNote].self)
        var detail: [Int: Note] = [:]
        for f in (try FileManager.default.contentsOfDirectory(atPath: dossier.path)).sorted() where f.hasPrefix("note_") && f.hasSuffix(".json") {
            let n = try lire(f, Note.self)
            detail[n.id] = n
        }
        notes = detail
        // Ici et pas dans `calendar.json`, que les tests du serveur lisent : une formation longue et deux rendez-vous, mardi ;
        // le soir, le même cours dans deux salles, dont un que le flux répète, puis un devoir à rendre (une minute, comme le serveur).
        let mardi = aujourdhui.lundi.ajouter(jours: 1)
        func duMardi(_ titre: String, _ debut: String, _ fin: String, _ espace: String = "entreprise", salle: String = "") -> Evenement {
            func a(_ jour: Jour, _ heure: String) -> Horodatage { Horodatage(date: Paris.debut(jour, heure: Heure(heure)!)) }
            return Evenement(title: titre, subject: titre, details: "", location: salle, start: a(mardi, debut),
                             end: a(fin == "00:00" ? mardi.ajouter(jours: 1) : mardi, fin), all_day: false, space: espace, event: nil)
        }
        calendrier = try lire("calendar.json", [Evenement].self, jours: semaines) + [
            duMardi("Formation sécurité des postes", "09:00", "17:30"),
            duMardi("Point avec Sofiane", "10:15", "11:00"),
            duMardi("Visite de la salle serveur", "14:00", "15:00"),
            duMardi("Soutien en maths", "18:00", "19:00", "ecole", salle: "Salle B204"),
            duMardi("Soutien en maths", "18:00", "19:00", "ecole", salle: "Salle A112"),
            duMardi("Soutien en maths", "18:00", "19:00", "ecole", salle: "Salle A112"),
            duMardi("Compte rendu à rendre", "23:59", "00:00", "ecole"),
        ]
        var evts: [Int: EvenementPerso] = [:]
        for f in (try FileManager.default.contentsOfDirectory(atPath: dossier.path)).sorted() where f.hasPrefix("event_") && f.hasSuffix(".json") {
            let e = try lire(f, EvenementPerso.self, jours: semaines)
            evts[e.id] = e
        }
        evenements = evts
        reglages = try lire("settings.json", Reglages.self)
        photo = try? Data(contentsOf: dossier.appendingPathComponent("avatar.jpg"))
        candidatures = try lire("candidatures.json", [Candidature].self)
        fichiers = try lire("files.json", [Fichier].self)
        dossiers = try lire("folders.json", [Dossier].self)
        modules = ModulesEssai(paquets: try lire("decks.json", [Paquet].self), fiches: try lire("deck_1_cards.json", [Fiche].self))
        var f: [String: Data] = [:]
        for (route, nom) in [("/spaces", "spaces.json"), ("/moi", "moi.json"), ("/spaces/perso/dashboard", "dashboard_perso.json")] {
            f[route] = try brut(nom)
        }
        fixes = f
    }

    static func json(_ url: URL) throws -> Any { try JSONSerialization.jsonObject(with: Data(contentsOf: url)) }

    private func ok<T: Encodable>(_ v: T, _ code: Int = 200) throws -> (Int, Data) { (code, try Self.encodeur.encode(v)) }
    private func absent(_ quoi: String) -> ErreurEssai { ErreurEssai(code: 404, message: "\(quoi) introuvable") }

    // MARK: Routes

    mutating func repondre(_ methode: String, _ chemin: String, _ query: [String: String], _ corps: [String: Any],
                           longueur: Int = 0, maintenant: Date) throws -> (Int, Data) {
        let seg = chemin.split(separator: "/").map(String.init)
        let aujourdhui = Paris.jour(maintenant)
        // « PATCH /tasks/# » : les numéros deviennent #, ids les garde dans l'ordre.
        let route = methode + " /" + seg.map { Int($0) == nil ? $0 : "#" }.joined(separator: "/")
        let ids = seg.compactMap { Int($0) }

        switch route {
        // Connexion : tout est accepté.
        case "POST /app/jeton":
            return (200, Data(#"{"acces":"essai","renouvellement":"essai","expire_dans":3600}"#.utf8))
        case "POST /app/revoquer":
            return (200, Data("{}".utf8))

        // Recherche (`q`) : comme le serveur, en plus simple. Celle des fichiers est dans EssaiFichiers.
        case "GET /notes" where query["q"] != nil:
            let mots = Recherche.mots(query["q"] ?? "")
            return try ok(resumes.filter { Recherche.correspond(mots, [$0.title, $0.excerpt, notes[$0.id]?.body_md ?? ""]) })

        case "GET /moi", "GET /spaces":
            return (200, fixes[chemin] ?? Data("[]".utf8))
        case "GET /spaces/perso/dashboard":
            return (200, fixes[chemin] ?? Data("{}".utf8))
        case "GET /settings": return try ok(reglages)
        case "GET /settings/avatar":
            guard reglages.has_avatar, let photo else { throw absent("photo") }
            return (200, photo)
        case "PATCH /settings":
            var actuel = (try JSONSerialization.jsonObject(with: Self.encodeur.encode(reglages))) as? [String: Any] ?? [:]
            for (k, v) in corps { actuel[k] = v }
            guard let nouveau = try? JSONDecoder().decode(Reglages.self, from: JSONSerialization.data(withJSONObject: actuel)) else {
                throw ErreurEssai(code: 400, message: "réglage invalide")
            }
            reglages = nouveau
            return try ok(reglages)

        case _ where seg.first == "candidatures":
            return try repondreCandidatures(methode, ids.first, corps, aujourdhui: aujourdhui)

        // Tâches
        case "GET /tasks":
            let statut = query["status"] ?? "open"
            let liste: [Tache]
            switch statut {
            case "all": liste = taches
            case "open": liste = taches.filter { !$0.done }
            default: liste = taches.filter { $0.status.rawValue == statut }
            }
            return try ok(liste)
        case "POST /tasks":
            if let deja = (corps["key"] as? String).flatMap({ cles[$0] }) {
                guard let t = taches.first(where: { $0.id == deja }) else { throw ErreurEssai(code: 410, message: "Cette tâche a déjà été créée, puis supprimée.") }
                return try ok(t, 201)
            }
            guard let titre = (corps["title"] as? String)?.trimmingCharacters(in: .whitespaces), !titre.isEmpty,
                  let espace = corps["space"] as? String else { throw ErreurEssai(code: 400, message: "title et space sont obligatoires") }
            let jour = (corps["due_date"] as? String).flatMap(Jour.init) ?? aujourdhui
            let t = Tache(id: (taches.map(\.id).max() ?? 0) + 1, title: titre, done: false, status: .todo, due_date: jour,
                          due_time: (corps["due_time"] as? String).flatMap(Heure.init),
                          priority: (corps["priority"] as? String).flatMap(PrioriteTache.init) ?? .normal,
                          note: corps["note"] as? String ?? "", items: [], repeat: corps["repeat"] as? String, space: espace, done_at: nil)
            taches.insert(t, at: 0)
            if let cle = corps["key"] as? String { cles[cle] = t.id }
            return try ok(t, 201)
        case "PATCH /tasks/#":
            let i = try indexTache(ids[0])
            try Self.modifier(&taches[i], corps, maintenant: maintenant)
            return try ok(taches[i])
        case "DELETE /tasks/#":
            taches.remove(at: try indexTache(ids[0]))
            return (204, Data())
        case "POST /tasks/#/items":
            let i = try indexTache(ids[0])
            guard let titre = corps["title"] as? String, !titre.isEmpty else { throw ErreurEssai(code: 400, message: "title est obligatoire") }
            let id = (taches.flatMap(\.items).map(\.id).max() ?? 0) + 1
            taches[i].items.append(SousTache(id: id, title: titre, done: false))
            return try ok(taches[i], 201)
        case "PATCH /tasks/#/items/#":
            let i = try indexTache(ids[0])
            guard let j = taches[i].items.firstIndex(where: { $0.id == ids[1] }) else { throw absent("sous-tâche") }
            if let t = corps["title"] as? String { taches[i].items[j].title = t }
            if let d = corps["done"] as? Bool { taches[i].items[j].done = d }
            return try ok(taches[i])
        case "DELETE /tasks/#/items/#":
            let i = try indexTache(ids[0])
            taches[i].items.removeAll { $0.id == ids[1] }
            return try ok(taches[i])

        // Notes
        case "GET /notes":
            // Le serveur cherche dans le titre et le texte ; ici, dans le titre et l'extrait.
            let mots = query["q"] ?? ""
            return try ok(resumes.filter {
                (query["space"] == nil || $0.space == query["space"])
                    && (mots.isEmpty || "\($0.title) \($0.excerpt)".localizedStandardContains(mots))
            })
        case "GET /notes/#":
            guard let n = ids.first, let note = notes[n] else { throw absent("note") }
            return try ok(note)
        case "POST /notes":
            if let deja = (corps["key"] as? String).flatMap({ clesDeNotes[$0] }) {
                guard let note = notes[deja] else { throw ErreurEssai(code: 410, message: "Cette note a déjà été créée, puis supprimée.") }
                return try ok(note, 201)
            }
            guard let espace = corps["space"] as? String else { throw ErreurEssai(code: 400, message: "space est obligatoire") }
            let id = max(resumes.map(\.id).max() ?? 0, notes.keys.max() ?? 0) + 1
            let h = Horodatage(date: maintenant)
            let note = Note(id: id, title: corps["title"] as? String ?? "", body_md: corps["body_md"] as? String ?? "", space: espace,
                            pinned: false, tags: corps["tags"] as? [String] ?? [], created_at: h, updated_at: h, revision: 0, folder: nil)
            notes[id] = note
            resumes.insert(Self.resume(note), at: 0)
            if let cle = corps["key"] as? String { clesDeNotes[cle] = id }
            return try ok(note, 201)
        case "PATCH /notes/#":
            guard let n = ids.first, var note = notes[n] ?? resumes.first(where: { $0.id == n }).map(Self.corpsVide) else { throw absent("note") }
            if let rev = corps["revision"] as? Int, let actuelle = note.revision, rev != actuelle {
                throw ErreurEssai(code: 409, message: "La note a changé depuis ta dernière lecture.")
            }
            if let t = corps["title"] as? String { note.title = t }
            if let b = corps["body_md"] as? String { note.body_md = b }
            if let a = corps["append"] as? String { note.body_md += (note.body_md.isEmpty ? "" : "\n\n") + a }
            if let p = corps["pinned"] as? Bool { note.pinned = p }
            if let s = corps["space"] as? String { note.space = s }
            for t in corps["add_tags"] as? [String] ?? [] where !note.tags.contains(t) { note.tags.append(t) }
            let retirer = corps["remove_tags"] as? [String] ?? []
            note.tags.removeAll { retirer.contains($0) }
            note.updated_at = Horodatage(date: maintenant)
            note.revision = (note.revision ?? 0) + 1
            notes[n] = note
            if let k = resumes.firstIndex(where: { $0.id == n }) { resumes[k] = Self.resume(note) } else { resumes.insert(Self.resume(note), at: 0) }
            return try ok(note)
        case "DELETE /notes/#":
            guard let n = ids.first, let resume = resumes.first(where: { $0.id == n }) else { throw absent("note") }
            notesSupprimees[n] = (resume, notes[n], Horodatage(date: maintenant))
            notes[n] = nil
            resumes.removeAll { $0.id == n }
            return (204, Data())
        case "GET /trash": return try ok(elementsDeLaCorbeille())
        case "POST /trash/note/#/restore":
            guard let n = ids.first, let gardee = notesSupprimees.removeValue(forKey: n) else { throw absent("note") }
            resumes.insert(gardee.resume, at: 0)
            notes[n] = gardee.note
            return (200, Data("{}".utf8))
        case "POST /notes/#/editeur":
            throw ErreurEssai(code: 403, message: "Mode d'essai : l'éditeur a besoin du serveur.")

        // Agenda
        case "GET /calendar":
            let de = query["from"].flatMap(Jour.init) ?? aujourdhui
            let a = query["to"].flatMap(Jour.init) ?? de.ajouter(jours: 6)
            let debut = Paris.instant(de, Heure(heure: 0, minute: 0)!)
            let fin = Paris.instant(a.ajouter(jours: 1), Heure(heure: 0, minute: 0)!)
            return try ok(calendrier.filter { $0.end.instant > debut && $0.start.instant < fin }
                .sorted { ($0.start, $0.end) < ($1.start, $1.end) })
        case "POST /calendar/refresh": return try ok(Actualisation(sources: 1, failures: 0))
        case "GET /events/#":
            guard let n = ids.first, let e = evenements[n] else { throw absent("événement") }
            return try ok(e)
        case "POST /events":
            guard let espace = corps["space"] as? String else { throw ErreurEssai(code: 400, message: "space est obligatoire") }
            var e = EvenementPerso(id: (evenements.keys.max() ?? 0) + 1, title: "", location: "", start: Horodatage(date: maintenant),
                                   end: Horodatage(date: maintenant), all_day: false, space: espace)
            try Self.modifier(&e, corps, aujourdhui: aujourdhui)
            evenements[e.id] = e
            calendrier.append(Evenement(e))
            return try ok(e, 201)
        case "PATCH /events/#":
            guard let n = ids.first, var e = evenements[n] else { throw absent("événement") }
            try Self.modifier(&e, corps, aujourdhui: aujourdhui)
            evenements[n] = e
            if let k = calendrier.firstIndex(where: { $0.event == n }) { calendrier[k] = Evenement(e) }
            return try ok(e)
        case "DELETE /events/#":
            guard let n = ids.first, evenements[n] != nil else { throw absent("événement") }
            evenements[n] = nil
            calendrier.removeAll { $0.event == n }
            return (204, Data())

        default:
            if let r = try repondreTableaux(methode, seg, query, corps, maintenant: maintenant) { return r }
            if let r = try repondreFichiers(methode, seg, query, corps, longueur: longueur, maintenant: maintenant) { return r }
            if let r = try repondreCompte(methode, chemin, corps, longueur: longueur, maintenant: maintenant) { return r }
            if let r = try repondreModules(methode, seg, query, corps, maintenant: maintenant) { return r }
            if ["messaging", "reports", "blocks"].contains(seg.first) { return try messagerie.repondre(route, ids, query, corps, maintenant: maintenant) }
            if methode == "GET" { throw absent("page") }
            throw ErreurEssai(code: 403, message: "Mode d'essai : cette action n'est pas disponible.")
        }
    }

    // MARK: Aides

    private func elementsDeLaCorbeille() -> [ElementCorbeille] {
        let espaces = (try? JSONDecoder().decode([Espace].self, from: fixes["/spaces"] ?? Data())) ?? []
        func element(_ genre: String, _ id: Int, _ nom: String, _ slug: String, _ date: Horodatage, contenu: String? = nil) -> ElementCorbeille {
            ElementCorbeille(kind: genre, id: id, name: nom, origin: espaces.first { $0.slug == slug }?.name ?? slug,
                             deleted_by: "toi", via: "l'app", deleted_at: date, contents: contenu)
        }
        var elements: [ElementCorbeille] = []
        for (id, garde) in notesSupprimees { elements.append(element("note", id, garde.resume.title, garde.resume.space, garde.date)) }
        for (id, garde) in tableaux.jetes { elements.append(element("tableau", id, garde.tableau.title, garde.tableau.space, garde.date)) }
        for (cle, garde) in corbeille {
            if let dossier = garde.dossiers.first(where: { cle == "dossier-\($0.id)" }) {
                let contenu = garde.fichiers.isEmpty ? nil : "\(garde.fichiers.count) fichiers"
                elements.append(element("dossier", dossier.id, dossier.name, dossier.space, garde.date, contenu: contenu))
            } else if let fichier = garde.fichiers.first {
                elements.append(element("fichier", fichier.id, fichier.name, fichier.space, garde.date))
            }
        }
        return elements.sorted { ($0.deleted_at, $0.id) > ($1.deleted_at, $1.id) }
    }

    private func indexTache(_ id: Int) throws -> Int {
        guard let i = taches.firstIndex(where: { $0.id == id }) else { throw absent("tâche") }
        return i
    }

    private static func resume(_ n: Note) -> ResumeNote {
        let extrait = String(n.body_md.replacingOccurrences(of: "\n", with: " ").prefix(120))
        return ResumeNote(id: n.id, title: n.title, space: n.space, pinned: n.pinned, tags: n.tags, excerpt: extrait, updated_at: n.updated_at)
    }

    private static func corpsVide(_ r: ResumeNote) -> Note {
        Note(id: r.id, title: r.title, body_md: r.excerpt, space: r.space, pinned: r.pinned, tags: r.tags,
             created_at: r.updated_at, updated_at: r.updated_at, revision: 0, folder: nil)
    }

    private static func modifier(_ t: inout Tache, _ c: [String: Any], maintenant: Date) throws {
        if let v = c["title"] as? String { t.title = v }
        if c["done"] != nil, c["status"] != nil { throw ErreurEssai(code: 400, message: "done ou status, pas les deux") }
        if let d = c["done"] as? Bool { t.status = d ? .done : .todo }
        if let s = c["status"] as? String, let st = StatutTache(rawValue: s) { t.status = st }
        t.done = t.status == .done
        t.done_at = t.done ? (t.done_at ?? Horodatage(date: maintenant)) : nil
        if c.keys.contains("due_date") {
            if let s = c["due_date"] as? String {
                guard let j = Jour(s) else { throw ErreurEssai(code: 400, message: "due_date : date attendue au format AAAA-MM-JJ") }
                t.due_date = j
            } else {
                t.due_date = nil
                t.due_time = nil
            }
        }
        if let s = c["due_time"] as? String { t.due_time = s.isEmpty ? nil : Heure(s) }
        if let p = (c["priority"] as? String).flatMap(PrioriteTache.init) { t.priority = p }
        if let n = c["note"] as? String { t.note = n }
        if let r = c["repeat"] as? String { t.repeat = r.isEmpty ? nil : r }
        if let s = c["space"] as? String { t.space = s }
    }

    private static func modifier(_ e: inout EvenementPerso, _ c: [String: Any], aujourdhui: Jour) throws {
        if let v = c["title"] as? String { e.title = v }
        if let v = c["location"] as? String { e.location = v }
        if let v = c["space"] as? String { e.space = v }
        if let v = c["all_day"] as? Bool { e.all_day = v }
        let jour = (c["date"] as? String).flatMap(Jour.init) ?? e.start.jour
        let debut = (c["start"] as? String).flatMap(Heure.init) ?? e.start.heure
        var fin = (c["end"] as? String).flatMap(Heure.init) ?? e.end.heure
        if e.all_day {
            e.start = Horodatage(instant: Paris.instant(jour, Heure(heure: 0, minute: 0)!), decalage: Paris.decalage(instant: Paris.instant(jour, Heure(heure: 0, minute: 0)!)))
            let suivant = Paris.instant(jour.ajouter(jours: 1), Heure(heure: 0, minute: 0)!)
            e.end = Horodatage(instant: suivant, decalage: Paris.decalage(instant: suivant))
            return
        }
        if fin <= debut { fin = Heure(heure: 23, minute: 59)! }
        let i = Paris.instant(jour, debut), j = Paris.instant(jour, fin)
        e.start = Horodatage(instant: i, decalage: Paris.decalage(instant: i))
        e.end = Horodatage(instant: j, decalage: Paris.decalage(instant: j))
    }
}

/// Décale chaque `AAAA-MM-JJ` et chaque instant ISO 8601 d'un nombre entier de jours, heure locale de Paris conservée.
enum Decalage {
    static func appliquer(_ donnees: Data, jours: Int) throws -> Data {
        guard jours != 0 else { return donnees }
        let objet = try JSONSerialization.jsonObject(with: donnees, options: [.fragmentsAllowed])
        return try JSONSerialization.data(withJSONObject: parcourir(objet, jours), options: [.fragmentsAllowed])
    }

    private static func parcourir(_ v: Any, _ jours: Int) -> Any {
        if let s = v as? String { return decaler(s, jours) }
        if let a = v as? [Any] { return a.map { parcourir($0, jours) } }
        if let d = v as? [String: Any] { return d.mapValues { parcourir($0, jours) } }
        return v
    }

    /// « weekly:3 » suit l'échéance décalée : la tâche se répète toujours le jour où elle est due.
    static func repetition(_ regle: String, _ jours: Int) -> String {
        guard regle.hasPrefix("weekly:") else { return regle }
        let decales = regle.dropFirst("weekly:".count).split(separator: ",").compactMap { Int($0) }
            .map { (($0 - 1 + jours) % 7 + 7) % 7 + 1 }
        return "weekly:" + decales.sorted().map(String.init).joined(separator: ",")
    }

    static func decaler(_ s: String, _ jours: Int) -> String {
        if let h = Horodatage(s) {
            let local = h.jour.ajouter(jours: jours)
            let secondes = (h.instant + h.decalage) % 86_400
            let propre = ((secondes % 86_400) + 86_400) % 86_400
            let heure = Heure(heure: propre / 3600, minute: propre % 3600 / 60)!
            let base = Paris.instant(local, heure) + propre % 60
            return Horodatage(instant: base, decalage: Paris.decalage(instant: base)).description
        }
        if let j = Jour(s) { return j.ajouter(jours: jours).description }
        return s
    }
}
#endif
