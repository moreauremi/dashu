import Observation
import SurvolKit
import SwiftUI

/// La séance en cours, une seule pour tous les appareils : le serveur la garde, l'app la décompte (`Compteur`). Un geste
/// se voit tout de suite, puis part ; un refus remet la séance du serveur et le dit.
@Observable @MainActor
final class ModeleMinuteur {
    enum Chargement: Equatable { case premier, pret, echec(ErreurSurvol) }

    private(set) var chargement = Chargement.premier
    private(set) var compteur: Compteur?
    private(set) var horsLigne = false
    /// La séance dont la tâche vient d'être cochée : « C'est fait » ne se redemande pas.
    private(set) var faite: Int?
    /// Les tâches ouvertes, à choisir au départ.
    private(set) var taches: [Tache] = []
    private(set) var notificationsRefusees = false
    /// Change au départ, à la pause et à la reprise : le léger retour haptique. Pas à la fin de la phase, qui a le sien.
    private(set) var departsEtPauses = 0
    var avis: Avis?

    @ObservationIgnored private let session: Session
    @ObservationIgnored private let espaces: EspaceActif
    /// Ce que le serveur a dit en dernier, sans les gestes en cours.
    @ObservationIgnored private var confirme: Compteur?
    @ObservationIgnored private var recue = Date.distantPast
    /// Les gestes partent un par un, dans l'ordre.
    @ObservationIgnored private(set) var file: Task<Void, Never>?
    /// Le compte de ces gestes s'est déconnecté : ni eux ni leur refus ne touchent le suivant.
    @ObservationIgnored private var abandonne = false
    @ObservationIgnored private var gestes = 0
    /// Change au départ et à la fin de chaque geste : une lecture qui en a croisé un est périmée.
    @ObservationIgnored private var version = 0

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
    }

    // MARK: Lire

    /// L'écran s'ouvre rempli, au bon chiffre : `Compteur` compte depuis la date de la copie. `charger` prend la suite.
    func montrerLaCopie() {
        guard chargement == .premier, let lu: Lu<EtatMinuteur> = session.client.enCache("/minuteur") else { return }
        ranger(lu.valeur, recue: lu.date)
    }

    func charger() async {
        let depart = version
        do {
            let flux: AsyncThrowingStream<Lu<EtatMinuteur>, Error> = session.client.lire("/minuteur", [:])
            for try await lu in flux {
                horsLigne = lu.horsLigne
                // Le cache passe d'abord : il n'écrase pas une réponse plus récente.
                guard version == depart, gestes == 0, lu.date > recue else { continue }
                ranger(lu.valeur, recue: lu.date)
            }
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
            let erreur = (error as? ErreurSurvol) ?? .illisible
            horsLigne = erreur.serveurInjoignable
            if chargement != .pret { chargement = .echec(erreur) }
        }
    }

    func chargerLesTaches() async {
        do {
            let lues: Lu<[Tache]> = try await session.client.derniere("/tasks")
            taches = lues.valeur.filter { espaces.montre($0.space) }
        } catch { session.noter(error) }
    }

    private func ranger(_ etat: EtatMinuteur, recue date: Date) {
        recue = date
        confirme = etat.session.map { Compteur(seance: $0, recue: date) }
        // La même phase, à une seconde près : rien à animer.
        withAnimation(chargement != .pret || confirme?.seance.phase == compteur?.seance.phase ? nil : .smooth) {
            compteur = confirme
            chargement = .pret
        }
    }

    // MARK: Agir

    func demarrer(tache: Int?, minutes: Int, pause: Int) async {
        // Au premier départ, jamais avant : c'est là que la notification sert.
        notificationsRefusees = await Autorisation.demander()
        let titre = taches.first { $0.id == tache }?.title ?? ""
        faite = nil
        montrer(Compteur.depart(tache: tache, titre: titre, minutes: minutes, pause: pause, a: Date()))
        departsEtPauses += 1
        envoyer("start", DepartMinuteur(task_id: tache, space: tache == nil ? espaces.slug : nil, minutes: minutes, break_minutes: pause))
    }

    func faire(_ geste: GesteMinuteur) {
        guard let compteur else { return }
        if geste == .done {
            faite = compteur.seance.id
        } else {
            montrer(compteur.apres(geste, a: Date()))
            if geste == .pause || geste == .resume { departsEtPauses += 1 }
        }
        envoyer(geste.rawValue, Vide())
    }

    /// La notification et l'écran verrouillé suivent le geste sans attendre le serveur : l'iPhone peut se verrouiller aussitôt.
    private func montrer(_ nouveau: Compteur?) {
        withAnimation(.smooth) { compteur = nouveau }
        // Un refus arrivé après « Se déconnecter » ne repose rien.
        if session.etat == .connectee { Systeme.suivre(nouveau, lancer: true) }
    }

    private func envoyer(_ action: String, _ corps: some Encodable & Sendable) {
        version += 1
        gestes += 1
        let client = session.client
        let precedent = file
        file = Task {
            await precedent?.value
            guard !abandonne else { return }
            do {
                let etat: EtatMinuteur = try await client.ecrire(.post, "/minuteur/\(action)", corps)
                gestes -= 1
                version += 1
                horsLigne = false
                // Un autre geste attend : sa réponse dira l'état final.
                guard gestes == 0 else { return }
                ranger(etat, recue: Date())
            } catch is CancellationError {
                abandonne = true
            } catch {
                gestes -= 1
                version += 1
                session.noter(error)
                dire((error as? ErreurSurvol) ?? .illisible, action)
                guard gestes == 0 else { return }
                if action == GesteMinuteur.done.rawValue { faite = nil }
                montrer(confirme)
                // Un autre appareil a pu agir entre-temps.
                await charger()
            }
        }
    }

    private func dire(_ erreur: ErreurSurvol, _ action: String) {
        let texte = switch erreur {
        case .deconnecte: ""
        case .conflit: action == "extend" ? "Une séance dure 4 h au plus." : "Une séance est déjà en cours."
        case .refus(code: 404, message: _):
            action == "done" ? "Cette tâche n’existe plus, ou tu n’y as plus accès." : "Cette séance est déjà finie."
        default: erreur.phrase
        }
        if !texte.isEmpty { avis = Avis(texte: texte, sorte: .echec) }
    }
}
