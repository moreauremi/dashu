import Observation
import SurvolKit
import SwiftUI

extension ReponsesEnAttente {
    /// À part en mode d'essai, et neuf à chaque lancement, comme les données d'essai.
    static var deLApp: ReponsesEnAttente {
        ReponsesEnAttente(dossier: ModeEssai.actif
            ? .temporaryDirectory.appending(path: "reponses-\(ProcessInfo.processInfo.processIdentifier)")
            : .applicationSupportDirectory.appending(path: "reponses"))
    }
}

extension FileEnAttente where Element == SeanceGardee {
    /// Dans le dossier des réponses : « Se déconnecter » efface les deux.
    static var deLApp: FileEnAttente<SeanceGardee> {
        FileEnAttente(dossier: ReponsesEnAttente.deLApp.dossier.appending(path: "seance"))
    }
}

/// Ce qu'il faut pour reprendre la dernière réponse.
struct DerniereReponse {
    let fiche: FicheSeance
    let reponse: ReponseFiche
    var sait: Bool { reponse.known }
}

/// Les paquets et la séance du jour. Les paquets et les fiches se modifient en ligne ; les réponses d'une séance se
/// gardent d'abord sur l'iPhone, puis partent.
@Observable @MainActor
final class ModeleRevisions {
    enum Chargement: Equatable { case premier, pret, echec(ErreurSurvol) }

    private(set) var chargement = Chargement.premier
    private(set) var horsLigne = false
    /// Les fiches à faire, sans celles dont la réponse attend le réseau.
    private(set) var aFaire: [FicheSeance] = []
    /// La séance quittée en route, si elle se reprend ici et aujourd'hui.
    private(set) var interrompue: SeanceGardee?
    /// La dernière réponse, tant qu'on peut encore l'annuler : elle attend sur l'iPhone et ne part pas.
    private(set) var annulable: DerniereReponse?
    var avis: Avis?
    private var tous: [Paquet] = []

    @ObservationIgnored let session: Session
    @ObservationIgnored private let espaces: EspaceActif
    /// Une réponse plus ancienne que l'espace ou l'écriture en cours ne compte plus.
    @ObservationIgnored private var version = 0
    @ObservationIgnored private var envoi: Task<Void, Never>?
    @ObservationIgnored private var encore = false

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
    }

    var paquets: [Paquet] { tous.filter { espaces.montre($0.space) } }

    /// Aucun paquet, dans aucun espace : la première ouverture.
    var aucunPaquet: Bool { tous.isEmpty }

    func paquet(_ id: Int) -> Paquet? { tous.first { $0.id == id } }

    /// Réviser demande de savoir qui répond, et de pouvoir l'écrire.
    var peutReviser: Bool { espaces.moi != nil && !espaces.lectureSeule }
    var peutModifier: Bool { !horsLigne && !espaces.lectureSeule }

    // MARK: Lire

    /// L'écran s'ouvre rempli ; `charger` prend la suite.
    func montrerLaCopie() {
        guard chargement == .premier,
              let paquets: Lu<[Paquet]> = session.client.enCache("/revisions/decks"),
              let seance: Lu<SeanceRevisions> = session.client.enCache("/revisions/session", filtre)
        else { return }
        tous = paquets.valeur
        aFaire = sansReponse(seance.valeur.cards)
        chargement = .pret
        relireLaSeance()
    }

    /// La vue d'ensemble réunit tous les espaces.
    private var filtre: [String: String] { espaces.slug == EspaceActif.ensemble ? [:] : ["space": espaces.slug] }

    func charger() async {
        version += 1
        let depart = version
        let enAttente = espaces.moi.map { !ReponsesEnAttente.deLApp.toutes(compte: $0.id).isEmpty } ?? false
        var erreur = await lire(depart)
        if enAttente {
            // Les réponses gardées changent la séance que rend le serveur : on la relit après elles.
            await Self.envoyerCeQuiAttend(session, espaces)
            erreur = await lire(depart)
        }
        guard depart == version, !Task.isCancelled, let erreur else { return }
        horsLigne = erreur.serveurInjoignable
        if chargement != .pret {
            chargement = .echec(erreur)
        } else if erreur != .deconnecte {
            avis = Avis(texte: erreur.phrase, sorte: .echec)
        }
    }

    /// Les paquets et la séance ensemble : l'un n'attend pas l'autre. Rend la première erreur.
    private func lire(_ depart: Int) async -> ErreurSurvol? {
        async let paquets = lirePaquets(depart)
        async let seance = lireSeance(depart)
        let (a, b) = await (paquets, seance)
        if a == nil, b == nil, depart == version, !Task.isCancelled { chargement = .pret }
        return a ?? b
    }

    private func lirePaquets(_ depart: Int) async -> ErreurSurvol? {
        await recevoir("/revisions/decks", [:], depart) { (lu: Lu<[Paquet]>) in tous = lu.valeur }
    }

    private func lireSeance(_ depart: Int) async -> ErreurSurvol? {
        await recevoir("/revisions/session", filtre, depart) { (lu: Lu<SeanceRevisions>) in
            horsLigne = lu.horsLigne
            aFaire = sansReponse(lu.valeur.cards)
            relireLaSeance()
        }
    }

    private func recevoir<T: Codable & Sendable>(
        _ chemin: String, _ query: [String: String], _ depart: Int, _ ranger: (Lu<T>) -> Void
    ) async -> ErreurSurvol? {
        do {
            let flux: AsyncThrowingStream<Lu<T>, Error> = session.client.lire(chemin, query)
            for try await lu in flux where depart == version {
                withAnimation(chargement == .pret ? .default : nil) { ranger(lu) }
            }
            return nil
        } catch is CancellationError {
            return nil
        } catch {
            session.noter(error)
            return (error as? ErreurSurvol) ?? .illisible
        }
    }

    private func sansReponse(_ fiches: [FicheSeance]) -> [FicheSeance] {
        guard let compte = espaces.moi?.id else { return fiches }
        return ReponsesEnAttente.deLApp.restantes(fiches, compte: compte)
    }

    // MARK: Reprendre

    func relireLaSeance() {
        interrompue = espaces.moi.flatMap { moi in
            FileEnAttente<SeanceGardee>.deLApp.toutes(compte: moi.id).first?
                .reprise(espace: espaces.slug, jour: Paris.jour(Date()), aFaire: aFaire)
        }
    }

    /// À chaque geste : l'app peut être tuée. Pas commencée ou finie, il n'y a rien à reprendre.
    func garder(_ seance: SeanceFiches, retournee: Bool) {
        guard let compte = espaces.moi?.id else { return }
        let gardee = SeanceGardee(compte: compte, espace: espaces.slug, jour: Paris.jour(Date()), seance: seance, retournee: retournee)
        if seance.courante == nil || (seance.faites == 0 && !retournee) {
            FileEnAttente<SeanceGardee>.deLApp.oublier(gardee)
        } else {
            // Un échec ne coûte que la reprise : les réponses, elles, sont gardées à part.
            try? FileEnAttente<SeanceGardee>.deLApp.garder(gardee)
        }
    }

    /// Quand reviennent les fiches de cette séance. `nil` si le serveur ne peut pas encore le dire (réseau, réponse en attente).
    func retours(_ seance: SeanceFiches) async -> [RetourDeFiches]? {
        guard let compte = espaces.moi?.id, ReponsesEnAttente.deLApp.toutes(compte: compte).isEmpty else { return nil }
        // La séance ne donne que le nom du paquet : deux homonymes se lisent tous les deux, `vues` fait le tri.
        let noms = Set(seance.fiches.map(\.deck))
        var fiches: [Fiche] = []
        for paquet in tous where noms.contains(paquet.name) {
            guard let lues: Lu<[Fiche]> = try? await session.client.derniere("/revisions/decks/\(paquet.id)/cards"), !lues.horsLigne else { return nil }
            fiches += lues.valeur
        }
        return RetourDeFiches.parJour(fiches, vues: seance.vues, aujourdhui: Paris.jour(Date()))
    }

    // MARK: Répondre

    /// Gardée sur l'iPhone avant tout : la séance continue sans réseau, même si l'app est tuée. La précédente part ; celle-ci
    /// attend, pour pouvoir être annulée, jusqu'à la suivante, la fin de la séance ou la sortie de l'écran.
    func repondre(_ fiche: FicheSeance, sait: Bool) {
        guard let compte = espaces.moi?.id else { return }
        let reponse = ReponseFiche(compte: compte, fiche: fiche.id, seen_at: fiche.seen_at, known: sait)
        // Retenue avant d'être écrite : un envoi qui passe entre les deux ne la prendrait pas.
        ReponseRetenue.partagee.retenir(reponse)
        do {
            try ReponsesEnAttente.deLApp.garder(reponse)
        } catch {
            ReponseRetenue.partagee.liberer()
            annulable = nil
            avis = Avis(texte: "Cette réponse n’a pas pu être gardée. Vérifie la place libre sur ton iPhone.", sorte: .echec)
            envoyer()
            return
        }
        annulable = DerniereReponse(fiche: fiche, reponse: reponse)
        aFaire.removeAll { $0.id == fiche.id }
        envoyer()
    }

    /// Reprend la dernière réponse, qui n'est jamais partie : la fiche est de nouveau à faire. `nil` si elle est déjà partie.
    func annulerLaDerniere() -> DerniereReponse? {
        guard let derniere = annulable else { return nil }
        annulable = nil
        guard ReponseRetenue.partagee.retient(derniere.reponse) else { return nil }
        // Le fichier d'abord : libérée avant, un envoi en route pourrait la prendre.
        ReponsesEnAttente.deLApp.oublier(derniere.reponse)
        _ = ReponseRetenue.partagee.reprendre()
        if !aFaire.contains(where: { $0.id == derniere.fiche.id }) { aFaire.insert(derniere.fiche, at: 0) }
        return derniere
    }

    /// Fin de la séance, écran quitté, app à l'arrière-plan : plus d'annulation, la dernière réponse part comme les autres.
    func liberer() {
        guard annulable != nil else { return }
        annulable = nil
        ReponseRetenue.partagee.liberer()
        envoyer()
    }

    /// Un seul envoi à la fois ; une réponse arrivée pendant ce temps part au tour suivant.
    private func envoyer() {
        guard envoi == nil else { encore = true; return }
        envoi = Task {
            repeat {
                encore = false
                await Self.envoyerCeQuiAttend(session, espaces)
            } while encore
            envoi = nil
        }
    }

    /// Attend la fin des envois : après elle, le serveur sait tout ce qu'il peut savoir.
    func finirLesEnvois() async { await envoi?.value }

    /// Aussi au réveil de l'app (`RacineView`), sans ouvrir Révisions. Un échec garde tout pour la prochaine fois.
    static func envoyerCeQuiAttend(_ session: Session, _ espaces: EspaceActif) async {
        guard let compte = espaces.moi?.id else { return }
        do {
            try await ReponsesEnAttente.deLApp.envoyer(client: session.client, compte: compte, retenue: .partagee)
        } catch { session.noter(error) }
    }

    // MARK: Les paquets et leurs fiches

    /// Rend l'erreur à montrer là où l'on a tapé. `nil` : fait, et la liste se relit.
    func modifier(_ appel: @Sendable (ClientAPI) async throws -> Void) async -> ErreurSurvol? {
        do {
            try await appel(session.client)
            Task { await charger() }
            return nil
        } catch {
            session.noter(error)
            return (error as? ErreurSurvol) ?? .illisible
        }
    }

    /// Les fiches d'un paquet : la copie, puis le serveur.
    func fiches(de paquet: Int, _ recevoir: ([Fiche]) -> Void) async -> ErreurSurvol? {
        do {
            let flux: AsyncThrowingStream<Lu<[Fiche]>, Error> = session.client.lire("/revisions/decks/\(paquet)/cards", [:])
            for try await lu in flux { recevoir(lu.valeur) }
            return nil
        } catch is CancellationError {
            return nil
        } catch {
            session.noter(error)
            return (error as? ErreurSurvol) ?? .illisible
        }
    }
}
