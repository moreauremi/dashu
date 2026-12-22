import Foundation
import Observation
import SurvolKit
import SwiftUI

/// Un endroit où l'on regarde : la racine d'un espace (`dossier` nul) ou un de ses dossiers.
struct Lieu: Hashable {
    let espace: String
    let dossier: Int?
}

/// Ce que l'on ouvre avec le système : l'aperçu (QuickLook), la feuille de partage, « Enregistrer dans Fichiers ».
enum Presentation: Identifiable {
    case partage(URL)
    case enregistrement(URL)

    var id: String {
        switch self {
        case .partage(let u): "partage-\(u.path)"
        case .enregistrement(let u): "enregistrement-\(u.path)"
        }
    }
}

/// Les fichiers et les dossiers de tous les espaces. Chaque geste part au serveur, puis change l'écran : un refus dit
/// pourquoi et ne laisse rien de moitié fait. Les fichiers ouverts vont dans `ouverts/`, dans le cache du compte
/// (protégé, hors sauvegarde, effacé à la déconnexion et au lancement suivant).
@Observable @MainActor
final class ModeleFichiers {
    enum Chargement: Equatable { case premier, pret, echec(ErreurSurvol) }

    private(set) var dossiers: [Dossier] = []
    private(set) var arbre = ArbreFichiers(dossiers: [])
    private(set) var fichiers: [Lieu: [Fichier]] = [:]
    private(set) var chargements: [Lieu: Chargement] = [:]
    /// La liste d'un lieu a atteint le plafond de 200 fichiers du serveur : la fin n'est pas montrée.
    private(set) var tronques: Set<Lieu> = []
    private(set) var stockage: Stockage?
    private(set) var horsLigne = false
    var avis: Avis?
    /// Ouvert par QuickLook.
    var apercu: URL?
    var presentation: Presentation?
    /// Un téléchargement en cours (le nom du fichier) ; on peut l'annuler.
    private(set) var telechargement: Fichier?

    let envois: EnvoisEnCours

    @ObservationIgnored private let session: Session
    @ObservationIgnored private let locaux: FichiersLocaux
    @ObservationIgnored private var tacheTelechargement: Task<Void, Never>?
    private static var purgeFaite = false

    init(session: Session) {
        self.session = session
        locaux = FichiersLocaux(cache: session.client.dossierDuCache)
        envois = EnvoisEnCours(session: session)
        // Une fois par lancement : ce qu'on avait ouvert hier ne reste pas sur le téléphone.
        if !Self.purgeFaite {
            Self.purgeFaite = true
            locaux.purgerOuverts()
        }
        envois.termine = { [weak self] fichier in self?.apparu(fichier) }
    }

    // MARK: Lire

    func fichiers(de lieu: Lieu, tri: TriFichiers) -> [Fichier] { tri.trier(fichiers[lieu] ?? []) }

    func sousDossiers(de lieu: Lieu) -> [Dossier] { arbre.enfants(de: lieu.dossier, espace: lieu.espace) }

    func chargement(de lieu: Lieu) -> Chargement { chargements[lieu] ?? .premier }

    /// Les fichiers d'un lieu. Les dossiers se chargent à part (`chargerTout`), en même temps.
    func charger(_ lieu: Lieu) async {
        var requete = ["space": lieu.espace, "limit": "200"]
        if let d = lieu.dossier { requete["folder"] = String(d) }
        do {
            let flux: AsyncThrowingStream<Lu<[Fichier]>, Error> = session.client.lire("/files", requete)
            for try await lu in flux {
                horsLigne = lu.horsLigne
                // Sans `folder`, le serveur rend aussi ce qui est rangé dans les dossiers : la racine ne garde que le sien.
                fichiers[lieu] = lieu.dossier == nil ? lu.valeur.filter { $0.folder == nil } : lu.valeur
                if lu.valeur.count >= 200 { tronques.insert(lieu) } else { tronques.remove(lieu) }
                chargements[lieu] = .pret
            }
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
            let erreur = (error as? ErreurSurvol) ?? .illisible
            if chargements[lieu] != .pret { chargements[lieu] = .echec(erreur) }
            else if erreur != .deconnecte { avis = Avis(texte: erreur.phrase, sorte: .echec) }
        }
    }

    /// Les fichiers du lieu, les dossiers et la jauge, en même temps.
    func chargerTout(_ lieu: Lieu) async {
        async let arbreCharge: Void = chargerDossiers()
        async let jaugeChargee: Void = chargerStockage()
        await charger(lieu)
        await arbreCharge
        await jaugeChargee
    }

    func chargerDossiers() async {
        do {
            let flux: AsyncThrowingStream<Lu<[Dossier]>, Error> = session.client.lire("/folders", [:])
            for try await lu in flux {
                dossiers = lu.valeur
                arbre = ArbreFichiers(dossiers: lu.valeur)
            }
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
        }
    }

    /// La jauge : sans la route `/files/stockage` (404), elle reste cachée et le serveur décide seul.
    func chargerStockage() async {
        do {
            let flux: AsyncThrowingStream<Lu<Stockage>, Error> = session.client.lire("/files/stockage", [:])
            for try await lu in flux { stockage = lu.valeur }
        } catch is CancellationError {
            return
        } catch ErreurSurvol.refus(code: 404, message: _) {
            stockage = nil
        } catch {
            session.noter(error)
        }
    }

    /// La recherche du serveur (nom, accents ignorés) dans un espace : tout ce qu'il contient, dossiers compris.
    func chercher(_ texte: String, espace: String) async -> [Fichier]? {
        do {
            let flux: AsyncThrowingStream<Lu<[Fichier]>, Error> = session.client.lire("/files", ["space": espace, "q": texte, "limit": "100"])
            var dernier: [Fichier]?
            for try await lu in flux { dernier = lu.valeur; horsLigne = lu.horsLigne }
            return dernier
        } catch is CancellationError {
            return nil
        } catch {
            session.noter(error)
            if (error as? ErreurSurvol) != .deconnecte { avis = Avis(texte: ((error as? ErreurSurvol) ?? .illisible).phrase, sorte: .echec) }
            return nil
        }
    }

    /// Un fichier que l'envoi vient de ranger : il entre dans la liste de son lieu, et la jauge se met à jour.
    private func apparu(_ fichier: Fichier) {
        let lieu = Lieu(espace: fichier.space, dossier: fichier.folder)
        var liste = fichiers[lieu] ?? []
        liste.removeAll { $0.id == fichier.id }
        liste.append(fichier)
        // Un lieu qu'on n'a pas encore ouvert se charge en entier à sa première visite.
        if chargements[lieu] != nil { fichiers[lieu] = liste }
        Task { await chargerStockage() }
    }

    // MARK: Ouvrir, partager, enregistrer

    func ouvrir(_ fichier: Fichier) { telecharger(fichier) { self.apercu = $0 } }
    func partager(_ fichier: Fichier) { telecharger(fichier) { self.presentation = .partage($0) } }
    func enregistrer(_ fichier: Fichier) { telecharger(fichier) { self.presentation = .enregistrement($0) } }

    func annulerTelechargement() {
        tacheTelechargement?.cancel()
        tacheTelechargement = nil
        telechargement = nil
    }

    private func telecharger(_ fichier: Fichier, suite: @escaping @MainActor (URL) -> Void) {
        guard telechargement == nil else { return }
        telechargement = fichier
        tacheTelechargement = Task {
            defer { telechargement = nil }
            do {
                let url = try await recevoir(fichier)
                if !Task.isCancelled { suite(url) }
            } catch is CancellationError {
                return
            } catch {
                session.noter(error)
                avis = Avis(texte: ((error as? ErreurSurvol) ?? .horsLigne).phrase, sorte: .echec)
            }
        }
    }

    /// Le fichier sur le téléphone : déjà là (ouvert plus tôt dans ce lancement), ou téléchargé vers un fichier, jamais en mémoire.
    private func recevoir(_ fichier: Fichier) async throws -> URL {
        let destination = locaux.destination(id: fichier.id, modifie: fichier.updated_at.instant, nom: fichier.name)
        if FileManager.default.fileExists(atPath: destination.path) { return destination }
        try locaux.preparer(destination.deletingLastPathComponent())
        if ModeEssai.actif {
            try Data("Fichier d’essai : \(fichier.name)\n".utf8).write(to: destination, options: .atomic)
        } else {
            let temporaire = try await TelechargeurFichiers.telecharger(session.client, "/files/\(fichier.id)/download")
            do { try FileManager.default.moveItem(at: temporaire, to: destination) } catch {
                try? FileManager.default.removeItem(at: temporaire)
                throw error
            }
        }
        locaux.proteger(destination)
        return destination
    }

    // MARK: Fichiers : renommer, déplacer, supprimer

    /// `saisi` : le nom sans l'extension, qui ne change jamais. Rend vrai si le serveur l'a pris.
    @discardableResult
    func renommer(_ fichier: Fichier, saisi: String) async -> Bool {
        guard let nom = NomsFichiers.renomme(ancien: fichier.name, saisi: saisi) else {
            avis = Avis(texte: "Donne un nom au fichier.", sorte: .echec)
            return false
        }
        if nom == fichier.name { return true }
        return await modifier(fichier, ModifFichier(name: nom))
    }

    /// `espace` : celui d'arrivée ; `dossier` nul : sa racine.
    @discardableResult
    func deplacer(_ fichier: Fichier, vers dossier: Int?, dans espace: String) async -> Bool {
        let ailleurs = espace != fichier.space
        return await modifier(fichier, ModifFichier(space: ailleurs ? espace : nil, folder: dossier.map { .valeur($0) } ?? .nul))
    }

    private func modifier(_ fichier: Fichier, _ modif: ModifFichier) async -> Bool {
        do {
            let neuf: Fichier = try await session.client.ecrire(.patch, "/files/\(fichier.id)", modif)
            retirer(fichier)
            apparu(neuf)
            return true
        } catch {
            signaler(error)
            return false
        }
    }

    func supprimer(_ fichier: Fichier) async {
        do {
            try await session.client.supprimer("/files/\(fichier.id)")
            retirer(fichier)
            await chargerStockage()
        } catch {
            signaler(error)
        }
    }

    private func retirer(_ fichier: Fichier) {
        for lieu in fichiers.keys { fichiers[lieu]?.removeAll { $0.id == fichier.id } }
    }

    // MARK: Dossiers : créer, renommer, déplacer, supprimer

    @discardableResult
    func creerDossier(_ nom: String, dans lieu: Lieu) async -> Bool {
        guard let propre = ArbreFichiers.nomPropre(nom) else {
            avis = Avis(texte: "Donne un nom au dossier.", sorte: .echec)
            return false
        }
        guard !arbre.nomPris(propre, parent: lieu.dossier, espace: lieu.espace) else {
            avis = Avis(texte: "Un dossier « \(propre) » existe déjà ici.", sorte: .echec)
            return false
        }
        do {
            let corps = NouveauDossier(name: propre, space: lieu.dossier == nil ? lieu.espace : nil, parent: lieu.dossier)
            let neuf: Dossier = try await session.client.ecrire(.post, "/folders", corps)
            changerDossiers(dossiers + [neuf])
            return true
        } catch {
            signaler(error)
            return false
        }
    }

    @discardableResult
    func renommer(_ dossier: Dossier, saisi: String) async -> Bool {
        guard let propre = ArbreFichiers.nomPropre(saisi) else {
            avis = Avis(texte: "Donne un nom au dossier.", sorte: .echec)
            return false
        }
        if propre == dossier.name { return true }
        guard !arbre.nomPris(propre, parent: dossier.parent, espace: dossier.space, sauf: dossier.id) else {
            avis = Avis(texte: "Un dossier « \(propre) » existe déjà ici.", sorte: .echec)
            return false
        }
        return await modifier(dossier, ModifDossier(name: propre))
    }

    @discardableResult
    func deplacer(_ dossier: Dossier, vers parent: Int?, dans espace: String) async -> Bool {
        let ailleurs = espace != dossier.space
        return await modifier(dossier, ModifDossier(space: ailleurs ? espace : nil, parent: parent.map { .valeur($0) } ?? .nul))
    }

    private func modifier(_ dossier: Dossier, _ modif: ModifDossier) async -> Bool {
        do {
            let neuf: Dossier = try await session.client.ecrire(.patch, "/folders/\(dossier.id)", modif)
            // Déplacé avec tout son contenu, éventuellement dans un autre espace : on relit tout.
            changerDossiers(dossiers.map { $0.id == neuf.id ? neuf : $0 })
            fichiers = [:]
            chargements = [:]
            await chargerDossiers()
            return true
        } catch {
            signaler(error)
            return false
        }
    }

    func supprimer(_ dossier: Dossier) async {
        do {
            try await session.client.supprimer("/folders/\(dossier.id)")
            let partis = arbre.descendants(de: dossier.id).union([dossier.id])
            changerDossiers(dossiers.filter { !partis.contains($0.id) })
            for lieu in fichiers.keys where lieu.dossier.map(partis.contains) == true { fichiers[lieu] = nil; chargements[lieu] = nil }
            await chargerStockage()
        } catch {
            signaler(error)
        }
    }

    private func changerDossiers(_ liste: [Dossier]) {
        dossiers = liste
        arbre = ArbreFichiers(dossiers: liste)
    }

    private func signaler(_ erreur: any Error) {
        session.noter(erreur)
        let e = (erreur as? ErreurSurvol) ?? .illisible
        if e != .deconnecte { avis = Avis(texte: e.phrase, sorte: .echec) }
    }
}
