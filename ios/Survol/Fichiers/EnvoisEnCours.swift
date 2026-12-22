import Observation
import SurvolKit
import SwiftUI
import UIKit

/// Un envoi dans la file : en attente, en cours, en pause (réseau), raté ou fini.
@Observable @MainActor
final class Transfert: Identifiable {
    enum Etat: Equatable {
        case attente, enCours
        /// Le réseau ou le serveur manque : l'envoi reprend seul au retour (ou par « Reprendre »).
        case pause(String)
        /// Refus définitif : il reste affiché jusqu'à ce qu'on le ferme.
        case echec(String)
        case termine
    }

    var envoi: EnvoiEnAttente
    var envoye = 0
    var etat = Etat.attente
    /// Le fichier est peut-être déjà au serveur : « Réessayer » le renvoie en entier, c'est à la personne d'en décider.
    var douteux = false
    @ObservationIgnored var tache: Task<Void, Never>?
    nonisolated let id: UUID

    init(_ envoi: EnvoiEnAttente) {
        self.envoi = envoi
        id = envoi.id
    }
}

/// Ce que l'on veut envoyer : un fichier déjà sur le téléphone (copie du sélecteur, appareil photo).
struct SourceEnvoi {
    let url: URL
    let nom: String
    /// `url` est celle d'un sélecteur de Fichiers : il faut en demander l'accès le temps de la copie.
    var accesProtege = false
    /// `url` est une copie temporaire à nous : on l'efface une fois copiée dans `envois/`.
    var effacerApres = false
}

/// Une photo destinée à une note, et où elle en est.
struct PhotoEnRoute: Equatable {
    enum Etat: Equatable {
        case enRoute
        case echec(String)
        /// Au serveur, sous ce numéro ; pas encore dans la note.
        case arrivee(Int)
    }

    let cle: UUID
    let nom: String
    let place: PlaceDansNote
    let etat: Etat
}

/// La file des envois : un à la fois, repris après une coupure ou un redémarrage (le serveur garde les octets reçus).
/// Une seule pour toute l'app (`Session.envois`) : deux enverraient chaque fichier deux fois. Ses fichiers sont à côté des
/// brouillons : ils survivent à une session expirée, et partent avec « Se déconnecter ».
@Observable @MainActor
final class EnvoisEnCours {
    private(set) var transferts: [Transfert] = []
    /// Les photos arrivées au serveur que leur note n'a pas encore.
    private var arrivees: [EnvoiEnAttente] = []
    var avis: Avis?
    /// Change quand toute la file est partie : un seul retour haptique pour vingt photos.
    private(set) var finis = 0
    /// Appelé avec le fichier rangé par le serveur.
    @ObservationIgnored var termine: (Fichier) -> Void = { _ in }

    @ObservationIgnored private let session: Session
    @ObservationIgnored private let journal: JournalEnvois
    @ObservationIgnored private let televerseur: Televerseur
    @ObservationIgnored private var actif: Transfert?
    @ObservationIgnored private var compte: Int?

    init(session: Session, dossier: URL = Brouillons.deLApp.dossier) {
        self.session = session
        journal = JournalEnvois(fichiers: FichiersLocaux(cache: dossier))
        televerseur = Televerseur(serveur: session.client)
    }

    /// Rien ne se montre ni ne part avant. Ce qui n'avait pas fini au dernier lancement repart tout de suite. Un journal
    /// illisible (iPhone verrouillé) se relit au prochain réveil.
    func ouvrir(compte: Int) {
        guard compte != self.compte else { return }
        journal.reprendre(FichiersLocaux(cache: session.client.dossierDuCache), compte: compte)
        guard let reste = try? journal.lister(compte: compte) else { return }
        oublier()
        self.compte = compte
        transferts = reste.filter { $0.fichier == nil }.map(Transfert.init)
        arrivees = reste.filter { $0.fichier != nil }
        lancer()
    }

    /// La session est finie : plus rien ne se montre ni ne part. Les fichiers restent, sauf si « Se déconnecter » les a effacés.
    func oublier() {
        actif?.tache?.cancel()
        actif = nil
        compte = nil
        transferts = []
        arrivees = []
    }

    var enCours: Bool { transferts.contains { $0.etat == .enCours || $0.etat == .attente } }

    // MARK: Ajouter

    /// Range une copie de chaque source dans `envois/`, et met l'envoi en file. Dit avant d'envoyer ce que le serveur refuserait
    /// (taille maximale, plafond du compte) quand la route `/files/stockage` le permet.
    /// `place` : la note qui attend la photo. Rend ce qui est entré dans la file.
    @discardableResult
    func ajouter(_ sources: [SourceEnvoi], dans lieu: Lieu, stockage: Stockage?, place: PlaceDansNote? = nil) -> [EnvoiEnAttente] {
        guard let compte else {
            avis = Avis(texte: "Survol ne connaît pas encore ton compte sur cet iPhone. Réessaie dans un instant.", sorte: .echec)
            return []
        }
        var refuses: [String] = []
        var ajoutes: [EnvoiEnAttente] = []
        var occupe = stockage?.used ?? 0
        for s in sources {
            let acces = s.accesProtege && s.url.startAccessingSecurityScopedResource()
            defer {
                if acces { s.url.stopAccessingSecurityScopedResource() }
                if s.effacerApres { try? FileManager.default.removeItem(at: s.url) }
            }
            let taille = try? s.url.resourceValues(forKeys: [.fileSizeKey]).fileSize
            guard let taille else {
                refuses.append("« \(NomsFichiers.nettoye(s.nom)) » n’a pas pu être lu.")
                continue
            }
            if let stockage, let refus = Stockage(used: occupe, cap: stockage.cap, max_upload: stockage.max_upload).refus(pour: taille) {
                refuses.append(Self.phrase(refus, nom: NomsFichiers.nettoye(s.nom)))
                continue
            }
            do {
                let envoi = try journal.ajouter(copiant: s.url, nom: s.nom, espace: lieu.espace, dossier: lieu.dossier, compte: compte, place: place)
                occupe += taille
                transferts.append(Transfert(envoi))
                ajoutes.append(envoi)
            } catch {
                refuses.append("« \(NomsFichiers.nettoye(s.nom)) » n’a pas pu être préparé. Il n’y a peut-être plus de place sur le téléphone.")
            }
        }
        if let premier = refuses.first {
            avis = Avis(texte: refuses.count == 1 ? premier : "\(refuses.count) fichiers n’ont pas été ajoutés. \(premier)", sorte: .echec)
        }
        lancer()
        return ajoutes
    }

    static func phrase(_ refus: RefusEnvoi, nom: String) -> String {
        switch refus {
        case .tropGros(let max):
            "« \(nom) » est trop gros : \(octets(max)) au plus par fichier."
        case .espacePlein(let restant, let plafond):
            "Pas assez de place pour « \(nom) » : il te reste \(octets(restant)) sur \(octets(plafond))."
        }
    }

    static func octets(_ n: Int) -> String { n.enOctets }

    // MARK: Gestes

    func annuler(_ t: Transfert) {
        t.tache?.cancel()
        journal.retirer(t.envoi)
        transferts.removeAll { $0.id == t.id }
        if actif?.id == t.id { actif = nil }
        lancer()
    }

    /// Après une pause, ou un refus : le serveur a pu changer d'avis (place libérée, essai précédent enfin fini).
    func reprendre(_ t: Transfert) {
        switch t.etat {
        case .pause, .echec: t.etat = .attente
        case .attente, .enCours, .termine: return
        }
        if t.douteux {
            t.douteux = false
            t.envoi.fini = nil
            t.envoi.upload = nil
            journal.recommencer(t.envoi)
        }
        lancer()
    }

    /// Le réseau est revenu (ou l'app est revenue au premier plan) : tout ce qui attendait repart.
    func reprendreTout() {
        for t in transferts { if case .pause = t.etat { t.etat = .attente } }
        lancer()
    }

    func fermer(_ t: Transfert) {
        if case .echec = t.etat { journal.retirer(t.envoi) }
        transferts.removeAll { $0.id == t.id }
    }

    /// Un fichier n'est pas encore au serveur (avant « Se déconnecter »).
    var resteUnFichier: Bool { transferts.contains { $0.envoi.place == nil && $0.etat != .termine } }

    /// Pour Fichiers. L'échec d'une photo de note se règle dans la note : la fermer d'ici la perdrait sans le dire.
    var montres: [Transfert] {
        transferts.filter { t in if case .echec = t.etat { t.envoi.place == nil } else { true } }
    }

    // MARK: Les photos des notes

    /// La photo d'une note n'est pas encore au serveur (avant « Se déconnecter »).
    var resteUnePhoto: Bool { transferts.contains { $0.envoi.place != nil && $0.etat != .termine } }

    func photos(de note: Int) -> [PhotoEnRoute] {
        var photos: [PhotoEnRoute] = []
        for t in transferts where t.etat != .termine {
            guard let place = t.envoi.place, place.note == note else { continue }
            var etat = PhotoEnRoute.Etat.enRoute
            if case .echec(let raison) = t.etat { etat = .echec(raison) }
            photos.append(PhotoEnRoute(cle: t.id, nom: t.envoi.nom, place: place, etat: etat))
        }
        for envoi in arrivees {
            guard let place = envoi.place, place.note == note, let fichier = envoi.fichier else { continue }
            photos.append(PhotoEnRoute(cle: envoi.id, nom: envoi.nom, place: place, etat: .arrivee(fichier)))
        }
        return photos
    }

    /// La note a l'image : plus rien à retenir.
    func posee(_ cle: UUID) {
        for envoi in arrivees where envoi.id == cle { journal.retirer(envoi) }
        arrivees.removeAll { $0.id == cle }
    }

    func reessayer(_ cle: UUID) {
        if let t = transferts.first(where: { $0.id == cle }) { reprendre(t) }
    }

    func retirer(_ cle: UUID) {
        if let t = transferts.first(where: { $0.id == cle && $0.etat != .termine }) { annuler(t) } else { posee(cle) }
    }

    // MARK: La file

    private func lancer() {
        guard actif == nil, compte != nil, session.etat == .connectee, let t = transferts.first(where: { $0.etat == .attente }) else { return }
        actif = t
        t.etat = .enCours
        t.tache = Task { await executer(t) }
    }

    private func executer(_ t: Transfert) async {
        let journal = self.journal
        do {
            let fichier = try await televerseur.envoyer(
                t.envoi, depuis: journal.fichier(de: t.envoi),
                ouvert: { id in Task { @MainActor in t.envoi.upload = id; journal.noterUpload(id, pour: t.envoi) } },
                finPartie: { Task { @MainActor in t.envoi.fini = true; journal.noterFin(pour: t.envoi) } },
                progression: { n in Task { @MainActor in t.envoye = max(t.envoye, n) } }
            )
            if t.envoi.place == nil {
                journal.retirer(t.envoi)
            } else {
                journal.noterFichier(fichier.id, pour: t.envoi)
                t.envoi.fichier = fichier.id
                // Retirée pendant la dernière réponse : le fichier est au serveur, mais la note n'en veut plus.
                if transferts.contains(where: { $0.id == t.id }) { arrivees.append(t.envoi) }
            }
            t.envoye = t.envoi.taille
            t.etat = .termine
            if !transferts.contains(where: { $0.etat == .attente }) { finis += 1 }
            termine(fichier)
            AccessibilityNotification.Announcement("\(fichier.name) est envoyé.").post()
            Task {
                try? await Task.sleep(for: .seconds(3))
                fermer(t)
            }
        } catch is CancellationError {
            // `annuler` a déjà tout rangé.
        } catch {
            classer(error, pour: t)
        }
        if actif?.id == t.id { actif = nil }
        lancer()
    }

    private func classer(_ erreur: any Error, pour t: Transfert) {
        session.noter(erreur)
        switch erreur {
        case let e as ErreurSurvol where e.serveurInjoignable || e == .deconnecte:
            t.etat = .pause(e == .deconnecte ? "Reconnecte-toi pour continuer l’envoi." : e.phrase + " L’envoi reprendra.")
        case let e as ErreurSurvol:
            // Refus du serveur (plafond, taille, droits) : à la personne de réessayer ou de fermer. La copie reste jusque-là :
            // une photo prise ici n'est peut-être nulle part ailleurs.
            t.etat = .echec(e.phrase)
        case let e as ErreurEnvoi where e == .peutEtreArrive:
            t.douteux = true
            t.etat = .echec("Il est peut-être déjà dans Fichiers. Regarde avant de réessayer.")
        case let e as ErreurEnvoi where e == .fichierIllisible && !UIApplication.shared.isProtectedDataAvailable:
            t.etat = .pause("L’envoi reprendra quand l’iPhone sera déverrouillé.")
        case let e as ErreurEnvoi where e == .fichierIllisible:
            journal.retirer(t.envoi)
            t.etat = .echec("Le fichier n’est plus lisible sur ce téléphone.")
        default:
            t.etat = .pause("L’envoi a été interrompu. Il reprendra.")
        }
    }
}
