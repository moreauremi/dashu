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
    /// Une note jamais créée (`PriseDeNote`) : son texte est tel que tapé, et cette clé nomme son fichier.
    var cle: String?
    /// Un envoi est déjà parti, sa réponse a pu se perdre : avant de recommencer, on regarde si la note existe.
    var essayee: Bool?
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

    static func pareil(_ note: Note, _ brouillon: Brouillon) -> Bool {
        func net(_ texte: String) -> String { texte.trimmingCharacters(in: .whitespacesAndNewlines) }
        return net(note.title) == net(brouillon.titre) && net(note.body_md) == net(brouillon.md)
    }

    private func creerCopie(_ brouillon: Brouillon, _ client: ClientAPI) async throws -> String {
        let titre = Self.titreDeCopie(brouillon.titre)
        _ = try await poster(titre, brouillon.md, brouillon.espace, client)
        return titre
    }

    private func poster(_ titre: String, _ md: String, _ espace: String, _ client: ClientAPI) async throws -> Note {
        do {
            return try await client.ecrire(.post, "/notes", NouvelleNote(title: titre, body_md: md, space: espace))
        } catch ErreurSurvol.refus {
            // L'espace n'est plus à nous : la note va dans Perso.
            return try await client.ecrire(.post, "/notes", NouvelleNote(title: titre, body_md: md, space: "perso"))
        }
    }

    // MARK: Les notes jamais créées

    /// Crée la note, une fois, et oublie son fichier. `nil` : le texte était vide.
    func creer(_ brouillon: Brouillon, _ client: ClientAPI) async throws -> Note? {
        guard let cle = brouillon.cle else { return nil }
        guard let texte = TexteLibre.note(titre: brouillon.titre, corps: brouillon.md) else {
            oublier(nouvelle: cle)
            return nil
        }
        if brouillon.essayee == true, let deja = try await dejaCreee(texte, client) {
            oublier(nouvelle: cle)
            return deja
        }
        var essai = brouillon
        essai.essayee = true
        // Sans place, l'envoi vaut mieux que l'abandon.
        try? garder(essai)
        let note = try await poster(texte.titre, texte.md, brouillon.espace, client)
        await Self.retenir(note)
        oublier(nouvelle: cle)
        return note
    }

    /// `POST /notes` n'a pas de clé d'envoi : après une réponse perdue, la note se reconnaît à son texte exact.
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
