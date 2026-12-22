import Observation
import SurvolKit
import SwiftUI

/// L'agenda de tous les espaces, chargé mois par mois : une grille de 42 jours sert le Mois et le Jour.
@Observable @MainActor
final class ModeleAgenda {
    enum Chargement: Equatable { case enCours, pret, echec(ErreurSurvol) }

    private(set) var jour: Jour
    /// Le premier jour du mois montré. On feuillette les mois sans changer de jour ; `allerA` ramène les deux.
    var mois: Jour
    private(set) var horsLigne = false
    var avis: Avis?

    private var parMois: [Jour: Lu<[Evenement]>] = [:]
    private var chargements: [Jour: Chargement] = [:]
    /// Supprimés à l'écran, en attente de la réponse du serveur.
    private var retires: Set<Int> = []

    @ObservationIgnored private let session: Session
    @ObservationIgnored private let espaces: EspaceActif

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
        let aujourdhui = Paris.jour(Date())
        jour = aujourdhui
        mois = aujourdhui.premierDuMois
    }

    func allerA(_ jour: Jour) {
        self.jour = jour
        mois = jour.premierDuMois
    }

    // MARK: Lire

    func chargement(du jour: Jour) -> Chargement { chargements[jour.premierDuMois] ?? .enCours }

    func journee(_ jour: Jour) -> JourneeAgenda {
        // Avant que son mois arrive, la grille du mois montré couvre déjà ses jours voisins.
        let sien = jour.premierDuMois
        return Agenda.journee(jour, parmi: visibles(parMois[sien] == nil ? mois : sien))
    }

    /// Les événements de la grille d'un mois, rangés par jour ; ceux de la journée entière d'abord.
    func grille(_ mois: Jour) -> [Jour: [Evenement]] {
        var parJour: [Jour: [Evenement]] = [:]
        let tries = visibles(mois).sorted { ($0.all_day ? 0 : 1, $0.start) < ($1.all_day ? 0 : 1, $1.start) }
        for evenement in tries {
            for jour in evenement.jours() { parJour[jour, default: []].append(evenement) }
        }
        return parJour
    }

    private func visibles(_ mois: Jour) -> [Evenement] {
        (parMois[mois]?.valeur ?? []).filter { evenement in
            espaces.montre(evenement.space) && !(evenement.event.map { retires.contains($0) } ?? false)
        }
    }

    func charger(_ mois: Jour) async {
        let grille = Agenda.grilleDuMois(contenant: mois)
        guard let premier = grille.first, let dernier = grille.last else { return }
        if chargements[mois] != .pret { chargements[mois] = .enCours }
        do {
            let flux: AsyncThrowingStream<Lu<[Evenement]>, Error> = session.client.lire(
                "/calendar", ["from": premier.description, "to": dernier.description]
            )
            for try await lu in flux {
                horsLigne = lu.horsLigne
                // Le cache passe d'abord : il n'écrase pas une réponse plus récente.
                if let connu = parMois[mois], lu.date <= connu.date { continue }
                parMois[mois] = lu
                chargements[mois] = .pret
            }
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
            if parMois[mois] == nil { chargements[mois] = .echec((error as? ErreurSurvol) ?? .illisible) }
        }
    }

    /// Tirer pour actualiser : le serveur relit d'abord les agendas importés.
    func actualiser() async {
        if !espaces.lectureSeule {
            let bilan: Actualisation? = try? await session.client.ecrire(.post, "/calendar/refresh", Vide())
            if let bilan, bilan.failures > 0 {
                avis = Avis(texte: "Un agenda importé n’a pas répondu. Tu vois sa dernière version.", sorte: .echec)
            }
        }
        await charger(mois)
    }

    // MARK: Écrire

    /// Crée (`id` absent) ou modifie. Rend l'erreur à montrer dans la feuille, où la saisie reste.
    func enregistrer(_ corps: CorpsEvenement, id: Int?) async -> ErreurSurvol? {
        do {
            let recu: EvenementPerso = if let id {
                try await session.client.ecrire(.patch, "/events/\(id)", corps)
            } else {
                try await session.client.ecrire(.post, "/events", corps)
            }
            let arrivee = recu.start.jour.premierDuMois
            await charger(mois)
            if arrivee != mois { await charger(arrivee) }
            allerA(recu.start.jour)
            return nil
        } catch {
            session.noter(error)
            return (error as? ErreurSurvol) ?? .illisible
        }
    }

    func supprimer(_ id: Int) {
        retires.insert(id)
        Task { [self] in
            do {
                try await session.client.supprimer("/events/\(id)")
                await charger(mois)
            } catch {
                session.noter(error)
                let erreur = (error as? ErreurSurvol) ?? .illisible
                if erreur != .deconnecte {
                    avis = Avis(
                        texte: erreur.phrase,
                        sorte: .echec,
                        action: Avis.Action(titre: "Réessayer") { [weak self] in self?.supprimer(id) }
                    )
                }
            }
            withAnimation { _ = retires.remove(id) }
        }
    }
}

extension Jour {
    var premierDuMois: Jour { ajouter(jours: 1 - jour) }

    /// Le premier jour du mois, `n` mois plus loin.
    func decale(mois n: Int) -> Jour {
        let rang = annee * 12 + mois - 1 + n
        return Jour(annee: rang / 12, mois: rang % 12 + 1, jour: 1) ?? premierDuMois
    }
}
