import Observation
import SurvolKit
import SwiftUI
import UIKit

/// L'agenda de tous les espaces, chargé mois par mois : une grille de 42 jours sert le Mois et le Jour.
@Observable @MainActor
final class ModeleAgenda {
    enum Chargement: Equatable { case enCours, pret, echec(ErreurSurvol) }

    private(set) var jour: Jour
    /// Le premier jour du mois montré. On feuillette les mois sans changer de jour ; `allerA` ramène les deux.
    var mois: Jour
    private(set) var horsLigne = false
    var avis: Avis?
    /// Change à chaque événement créé ou modifié : le retour haptique.
    private(set) var enregistres = 0

    private var parMois: [Jour: Lu<[Evenement]>] = [:]
    /// Les événements de chaque mois lu, rangés par jour une seule fois ; ceux de la journée entière d'abord.
    private var rangees: [Jour: [Jour: [Evenement]]] = [:]
    private var chargements: [Jour: Chargement] = [:]
    /// Supprimés à l'écran, en attente de la réponse du serveur.
    private var retires: Set<Int> = []

    /// Change à chaque écriture : une lecture demandée avant elle est périmée.
    @ObservationIgnored private var version = 0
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

    /// Glisse vers le jour voisin. Plus loin, y va d'un coup : l'animation traverserait toutes les journées.
    func glisserVers(_ jour: Jour) {
        let voisin = abs(self.jour.jours(jusqua: jour)) <= 1 && !UIAccessibility.isReduceMotionEnabled
        withAnimation(voisin ? .snappy : nil) { allerA(jour) }
    }

    // MARK: Lire

    func chargement(du jour: Jour) -> Chargement { chargements[jour.premierDuMois] ?? .enCours }

    func journee(_ jour: Jour) -> JourneeAgenda {
        // Avant que son mois arrive, la grille du mois montré couvre déjà ses jours voisins.
        let sien = jour.premierDuMois
        let duJour = rangees[parMois[sien] == nil ? mois : sien]?[jour] ?? []
        return Agenda.journee(jour, parmi: duJour.filter { visible($0) })
    }

    /// Les événements de la grille d'un mois, rangés par jour ; ceux de la journée entière d'abord.
    func grille(_ mois: Jour) -> [Jour: [Evenement]] {
        (rangees[mois] ?? [:]).mapValues { duJour in duJour.filter { visible($0) } }
    }

    private func visible(_ evenement: Evenement) -> Bool {
        espaces.montre(evenement.space) && !(evenement.event.map { retires.contains($0) } ?? false)
    }

    private nonisolated static func ranger(_ evenements: [Evenement]) -> [Jour: [Evenement]] {
        var parJour: [Jour: [Evenement]] = [:]
        for evenement in evenements.sorted(by: { ($0.all_day ? 0 : 1, $0.start) < ($1.all_day ? 0 : 1, $1.start) }) {
            for jour in evenement.jours() { parJour[jour, default: []].append(evenement) }
        }
        return parJour
    }

    /// Un mois d'emploi du temps se range hors du fil principal : on glisse peut-être d'un jour à l'autre.
    @concurrent private nonisolated static func rangerAPart(_ evenements: [Evenement]) async -> [Jour: [Evenement]] { ranger(evenements) }

    private static func demande(_ mois: Jour) -> [String: String] {
        let grille = Agenda.grilleDuMois(contenant: mois)
        return ["from": grille[0].description, "to": grille[41].description]
    }

    /// La copie de l'iPhone, avant la première image : l'écran s'ouvre rempli. `charger` prend la suite.
    func montrerLaCopie(_ mois: Jour) {
        guard parMois[mois] == nil, let lu: Lu<[Evenement]> = session.client.enCache("/calendar", Self.demande(mois)) else { return }
        parMois[mois] = lu
        rangees[mois] = Self.ranger(lu.valeur)
        chargements[mois] = .pret
    }

    func charger(_ mois: Jour) async {
        let demande = Self.demande(mois)
        let depart = version
        if chargements[mois] != .pret { chargements[mois] = .enCours }
        do {
            let flux: AsyncThrowingStream<Lu<[Evenement]>, Error> = session.client.lire("/calendar", demande)
            for try await lu in flux {
                horsLigne = lu.horsLigne
                // Le cache passe d'abord : il n'écrase pas une réponse plus récente.
                if let connu = parMois[mois], lu.date <= connu.date { continue }
                let parJour = await Self.rangerAPart(lu.valeur)
                // Un événement a changé pendant la lecture : elle date d'avant, on redemande.
                guard version == depart else {
                    // Sa copie est déjà sur l'iPhone : datée pareil, elle ne repassera pas.
                    if let connu = parMois[mois] { parMois[mois] = Lu(valeur: connu.valeur, date: lu.date, horsLigne: connu.horsLigne) }
                    return await charger(mois)
                }
                // Une autre réponse a pu arriver pendant le rangement.
                if let connu = parMois[mois], lu.date <= connu.date { continue }
                let change = parMois[mois].map { $0.valeur != lu.valeur } ?? false
                withAnimation(change ? .snappy : nil) {
                    parMois[mois] = lu
                    rangees[mois] = parJour
                }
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
            // La réponse suffit à l'écran : la feuille se ferme sans attendre la relecture.
            withAnimation(.snappy) { remplacer(recu.id, par: Evenement(recu)) }
            enregistres += 1
            glisserVers(recu.start.jour)
            let affiche = mois
            Task { await charger(affiche) }
            return nil
        } catch {
            session.noter(error)
            return (error as? ErreurSurvol) ?? .illisible
        }
    }

    /// Dans tous les mois lus : une grille montre aussi les jours de ses voisins.
    private func remplacer(_ id: Int, par evenement: Evenement?) {
        version += 1
        for (mois, lu) in parMois {
            var liste = lu.valeur.filter { $0.event != id }
            if let evenement, Agenda.grilleDuMois(contenant: mois).contains(where: { evenement.couvre($0) }) { liste.append(evenement) }
            parMois[mois] = Lu(valeur: liste, date: lu.date, horsLigne: lu.horsLigne)
            rangees[mois] = Self.ranger(liste)
        }
    }

    func supprimer(_ id: Int) {
        withAnimation { _ = retires.insert(id) }
        Task { [self] in
            do {
                try await session.client.supprimer("/events/\(id)")
                remplacer(id, par: nil)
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
