import CryptoKit
import Foundation
import SurvolKit

/// Le texte d'une note que le serveur n'a pas encore : un fichier par note, écrit pendant la frappe.
/// L'app peut être tuée à tout moment. Rien ici n'est écrit dans un journal.
struct Brouillon: Codable, Equatable, Sendable {
    /// Le compte qui l'a écrit : jamais envoyé depuis un autre.
    let compte: Int
    let note: Int
    let espace: String
    var titre: String
    var md: String
    /// La version de la note que ce texte remplace. `nil` : à garder comme copie, quoi qu'il arrive.
    var revision: Int?
    /// Une note jamais créée (`PriseDeNote`) : son texte est tel que tapé. Cette clé nomme son fichier, et sert de clé d'envoi.
    var cle: String?
    /// Un envoi est déjà parti, sa réponse a pu se perdre : avant de recommencer, on regarde si la note existe.
    var essayee: Bool?
    var depart: Depart?

    /// Ce que le serveur a peut-être reçu en premier : c'est cette version que rendra un second envoi, pas la nôtre.
    struct Depart: Codable, Equatable, Sendable {
        let titre: String
        let md: String
        /// Le serveur connaissait les clés à ce moment-là. Sinon il a ignoré la nôtre.
        let protegee: Bool
    }
}

/// Le dossier des brouillons. Il survit à une session expirée (« Ce que tu as écrit est gardé »), pas à « Se déconnecter ».
struct Brouillons: Sendable {
    let dossier: URL

    static let deLApp = pour(essai: ModeEssai.actif)

    /// À part en mode d'essai : un vrai brouillon ne doit pas partir vers le faux serveur.
    static func pour(essai: Bool) -> Brouillons {
        let racine = essai ? URL.temporaryDirectory : URL.applicationSupportDirectory
        return Brouillons(dossier: racine.appending(path: "brouillons"))
    }

    func garder(_ brouillon: Brouillon) throws {
        let fichiers = FileManager.default
        if !fichiers.fileExists(atPath: dossier.path(percentEncoded: false)) {
            try fichiers.createDirectory(at: dossier, withIntermediateDirectories: true)
            var dossier = dossier
            var valeurs = URLResourceValues()
            valeurs.isExcludedFromBackup = true
            try dossier.setResourceValues(valeurs)
        }
        // Une copie a son propre fichier : le prochain brouillon de la note ne doit pas la remplacer.
        let nom = brouillon.cle.map { "nouvelle-\($0)" }
            ?? (brouillon.revision == nil ? "copie-\(UUID().uuidString)" : "note-\(brouillon.note)")
        try JSONEncoder().encode(brouillon)
            .write(to: dossier.appending(path: "\(nom).json"), options: [.atomic, .completeFileProtectionUnlessOpen])
    }

    /// Efface le brouillon seulement si c'est ce texte. Rend faux s'il en reste un autre.
    func oublier(note: Int, si texte: (titre: String, md: String)) -> Bool {
        if let garde = lire(note: note), (garde.titre, garde.md) != texte { return false }
        oublier(note: note)
        return true
    }

    /// Sans condition : la personne a choisi, ou une copie vient d'être écrite.
    func oublier(note: Int) { try? FileManager.default.removeItem(at: dossier.appending(path: "note-\(note).json")) }

    func oublier(nouvelle cle: String) { try? FileManager.default.removeItem(at: dossier.appending(path: "nouvelle-\(cle).json")) }

    /// Le brouillon devient une copie, dans son propre fichier : la note peut se rouvrir et en écrire un autre.
    func mettreDeCote(note: Int) throws {
        guard var copie = lire(note: note) else { return }
        copie.revision = nil
        try garder(copie)
        oublier(note: note)
    }

    func lire(note: Int) -> Brouillon? { Self.lire(dossier.appending(path: "note-\(note).json")) }

    func effacerTout() { try? FileManager.default.removeItem(at: dossier) }

    var tous: [(fichier: URL, brouillon: Brouillon)] {
        let fichiers = (try? FileManager.default.contentsOfDirectory(at: dossier, includingPropertiesForKeys: nil)) ?? []
        return fichiers.compactMap { fichier in Self.lire(fichier).map { (fichier, $0) } }
    }

    private static func lire(_ fichier: URL) -> Brouillon? {
        (try? Data(contentsOf: fichier)).flatMap { try? JSONDecoder().decode(Brouillon.self, from: $0) }
    }

    /// Envoie ce qui attend, sauf la note ouverte dans l'éditeur, qui s'en charge. Rend les titres des copies créées.
    /// Un échec laisse le fichier : on recommence au prochain réveil.
    func envoyer(client: ClientAPI, compte: Int, sauf ouverte: Int? = nil) async throws -> [String] {
        try await envoyerLesNouvelles(client: client, compte: compte)
        var copies: [String] = []
        for (fichier, brouillon) in tous where brouillon.compte == compte && brouillon.cle == nil && (brouillon.note != ouverte || brouillon.revision == nil) {
            if let copie = try await envoyer(brouillon, client) { copies.append(copie) }
            // Un brouillon plus récent a pu prendre sa place pendant l'envoi.
            if Self.lire(fichier) == brouillon { try? FileManager.default.removeItem(at: fichier) }
        }
        return copies
    }

    /// Les notes jamais créées, seules : `RacineView` les envoie de n'importe quel écran, sans savoir quelle note est ouverte.
    func envoyerLesNouvelles(client: ClientAPI, compte: Int) async throws {
        for (fichier, brouillon) in tous where brouillon.compte == compte {
            guard let cle = brouillon.cle, await Self.reserver(cle) else { continue }
            var panne: (any Error)?
            do {
                // Relu une fois réservé : un autre réveil a pu l'envoyer entre-temps.
                if let courant = Self.lire(fichier) { _ = try await creer(courant, client) }
            } catch let erreur as ErreurSurvol where !erreur.serveurInjoignable && erreur != .deconnecte {
                // Refusé (trop long…) : il reste dans la liste, et n'empêche pas les autres de partir.
            } catch {
                panne = error
            }
            await Self.rendre(cle)
            if let panne { throw panne }
        }
    }

    private func envoyer(_ brouillon: Brouillon, _ client: ClientAPI) async throws -> String? {
        guard let revision = brouillon.revision else { return try await creerCopie(brouillon, client) }
        do {
            let _: Note = try await client.ecrire(
                .patch, "/notes/\(brouillon.note)",
                ModifNote(title: brouillon.titre, body_md: brouillon.md, revision: revision)
            )
            return nil
        } catch ErreurSurvol.conflit {
            // Peut-être déjà arrivé : la réponse s'était perdue, ou un autre appareil l'a enregistré.
            var actuelle: Note?
            let flux: AsyncThrowingStream<Lu<Note>, Error> = client.lire("/notes/\(brouillon.note)", [:])
            for try await lu in flux { actuelle = lu.valeur }
            if let actuelle, Self.pareil(actuelle, brouillon) { return nil }
            return try await creerCopie(brouillon, client)
        } catch ErreurSurvol.refus(code: 404, message: _) {
            return try await creerCopie(brouillon, client)
        }
    }

    static func pareil(_ note: Note, _ brouillon: Brouillon) -> Bool { pareil(note, brouillon.titre, brouillon.md) }

    private static func pareil(_ note: Note, _ titre: String, _ md: String) -> Bool {
        func net(_ texte: String) -> String { texte.trimmingCharacters(in: .whitespacesAndNewlines) }
        return net(note.title) == net(titre) && net(note.body_md) == net(md)
    }

    private func creerCopie(_ brouillon: Brouillon, _ client: ClientAPI) async throws -> String {
        // 410 : créée par un envoi précédent, puis supprimée. Elle ne revient pas.
        do { _ = try await copier(brouillon, client) } catch ErreurSurvol.refus(code: 410, message: _) {}
        return Self.titreDeCopie(brouillon.titre)
    }

    private func copier(_ brouillon: Brouillon, _ client: ClientAPI) async throws -> Note {
        try await poster(Self.titreDeCopie(brouillon.titre), brouillon.md, brouillon.espace, cle: Self.cleDeCopie(brouillon), client)
    }

    /// La même pour le même texte de la même note : rien à garder pour qu'une copie renvoyée soit reconnue.
    private static func cleDeCopie(_ brouillon: Brouillon) -> String {
        let texte = "\(brouillon.compte)\n\(brouillon.note)\n\(brouillon.titre)\n\(brouillon.md)"
        return "copie-" + SHA256.hash(data: Data(texte.utf8)).prefix(16).map { String(format: "%02x", $0) }.joined()
    }

    private func poster(_ titre: String, _ md: String, _ espace: String, cle: String, _ client: ClientAPI) async throws -> Note {
        do {
            return try await client.ecrire(.post, "/notes", NouvelleNote(title: titre, body_md: md, space: espace, key: cle))
        } catch ErreurSurvol.refus(code: let code, message: _) where code != 410 {
            // L'espace n'est plus à nous : la note va dans Perso. Après un refus, la clé n'a pas servi.
            return try await client.ecrire(.post, "/notes", NouvelleNote(title: titre, body_md: md, space: "perso", key: cle))
        }
    }

    // MARK: Les notes jamais créées

    /// À noter avant l'envoi. Un envoi d'avant ces marques est parti sans clé : `protegee` reste faux.
    static func depart(_ brouillon: Brouillon, _ client: ClientAPI) -> Brouillon.Depart? {
        if let deja = brouillon.depart { return deja }
        guard let texte = TexteLibre.note(titre: brouillon.titre, corps: brouillon.md) else { return nil }
        return .init(titre: texte.titre, md: texte.md, protegee: brouillon.essayee != true && clesConnues(client))
    }

    /// `note_keys` de `GET /moi`, dans sa dernière copie.
    private static func clesConnues(_ client: ClientAPI) -> Bool {
        let moi: Lu<Moi>? = client.enCache("/moi")
        return moi?.valeur.note_keys == true
    }

    /// Crée la note, une fois, et oublie son fichier. `nil` : le texte était vide, ou la note a été supprimée ailleurs.
    func creer(_ brouillon: Brouillon, _ client: ClientAPI) async throws -> Note? {
        guard let cle = brouillon.cle else { return nil }
        guard let texte = TexteLibre.note(titre: brouillon.titre, corps: brouillon.md), let depart = Self.depart(brouillon, client) else {
            oublier(nouvelle: cle)
            return nil
        }
        // Partie avec une clé que le serveur a retenue : il la reconnaîtra lui-même.
        let reconnue = depart.protegee && Self.clesConnues(client)
        if brouillon.essayee == true, !reconnue, let deja = try await dejaCreee(texte, client) {
            oublier(nouvelle: cle)
            return deja
        }
        var essai = brouillon
        essai.essayee = true
        essai.depart = depart
        // Sans place, l'envoi vaut mieux que l'abandon.
        try? garder(essai)
        // Ce qu'on a tapé depuis le premier envoi, prêt à devenir une note à part.
        let suite = Brouillon(compte: brouillon.compte, note: 0, espace: brouillon.espace, titre: texte.titre, md: texte.md, revision: nil)
        let change = texte != (depart.titre, depart.md)
        var note: Note
        do {
            note = try await poster(texte.titre, texte.md, brouillon.espace, cle: cle, client)
            // Pas changée ici : la version du serveur gagne, même modifiée ailleurs entre-temps.
            if change, !Self.pareil(note, suite) {
                if Self.pareil(note, depart.titre, depart.md) {
                    note = try await client.ecrire(
                        .patch, "/notes/\(note.id)", ModifNote(title: texte.titre, body_md: texte.md, revision: note.revision)
                    )
                } else {
                    // Changée des deux côtés : rien n'est écrasé.
                    _ = try await creerCopie(suite, client)
                }
            }
        } catch ErreurSurvol.refus(code: 410, message: _) {
            // Créée par un envoi précédent, puis supprimée ailleurs : elle ne revient pas. Ce qu'on a tapé depuis, si.
            guard change else {
                oublier(nouvelle: cle)
                return nil
            }
            note = try await copier(suite, client)
        }
        await Self.retenir(note)
        oublier(nouvelle: cle)
        return note
    }

    /// Partie sans clé d'envoi (serveur plus ancien) : après une réponse perdue, la note se reconnaît à son texte exact.
    private func dejaCreee(_ texte: (titre: String, md: String), _ client: ClientAPI) async throws -> Note? {
        var recentes: [ResumeNote] = []
        let flux: AsyncThrowingStream<Lu<[ResumeNote]>, Error> = client.lire("/notes", ["limit": "20"])
        for try await lu in flux {
            // Une copie de l'iPhone ne dirait rien de l'envoi perdu.
            if lu.horsLigne { throw ErreurSurvol.horsLigne }
            recentes = lu.valeur
        }
        for resume in recentes where resume.title == texte.titre || texte.titre.isEmpty {
            var entiere: Note?
            let flux: AsyncThrowingStream<Lu<Note>, Error> = client.lire("/notes/\(resume.id)", [:])
            for try await lu in flux { entiere = lu.valeur }
            if let entiere, entiere.title == texte.titre, entiere.body_md.trimmingCharacters(in: .whitespacesAndNewlines) == texte.md { return entiere }
        }
        return nil
    }

    /// Les pages encore ouvertes : leur texte n'est pas fini, le réveil ne l'envoie pas. Oubliées avec elles.
    @MainActor private static let ouvertes = NSMapTable<NSString, PriseDeNote>.strongToWeakObjects()
    /// Ceux qu'un envoi tient déjà : l'Accueil et Notes se réveillent ensemble.
    @MainActor private static var enVol: Set<String> = []

    /// Celles qu'on vient de créer : la liste gardée sur l'iPhone ne les a pas encore. Une liste plus récente les remplace.
    @MainActor private(set) static var creees: [(note: ResumeNote, le: Date)] = []
    @MainActor private static func retenir(_ note: Note) { creees.append((ResumeNote(note), Date())) }

    @MainActor static func tenir(_ prise: PriseDeNote) { ouvertes.setObject(prise, forKey: prise.cle as NSString) }
    @MainActor static func libre(_ cle: String) -> Bool { ouvertes.object(forKey: cle as NSString) == nil && !enVol.contains(cle) }
    @MainActor private static func reserver(_ cle: String) -> Bool { libre(cle) && enVol.insert(cle).inserted }
    @MainActor private static func rendre(_ cle: String) { enVol.remove(cle) }

    /// 200 caractères au plus, comme le serveur (`TITLE_MAX_CHARS`).
    static func titreDeCopie(_ titre: String) -> String {
        let suite = " (copie de l’iPhone)"
        return String((titre.isEmpty ? "Sans titre" : titre).prefix(200 - suite.count)) + suite
    }
}
