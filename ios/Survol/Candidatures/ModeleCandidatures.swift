import Observation
import SurvolKit
import SwiftUI

/// Les candidatures du compte. Un changement d'étape ou une suppression se voit tout de suite, puis part au
/// serveur ; un refus remet la liste du serveur et le dit.
@Observable @MainActor
final class ModeleCandidatures {
    enum Chargement: Equatable { case premier, pret, echec(ErreurSurvol) }

    private(set) var candidatures: [Candidature] = []
    private(set) var chargement = Chargement.premier
    private(set) var horsLigne = false
    var avis: Avis?

    @ObservationIgnored private let session: Session
    /// Ce que le serveur a confirmé, sans les gestes en cours.
    @ObservationIgnored private var confirmees: [Candidature] = []
    @ObservationIgnored private var recue = Date.distantPast
    /// Les écritures partent une par une, dans l'ordre des gestes.
    @ObservationIgnored private var file: Task<Void, Never>?
    @ObservationIgnored private var ecritures = 0
    /// Compte les écritures depuis le début : une liste demandée avant l'une d'elles est périmée.
    @ObservationIgnored private var version = 0

    init(session: Session) { self.session = session }

    func candidature(_ id: Int) -> Candidature? { candidatures.first { $0.id == id } }

    /// L'écran s'ouvre rempli ; `charger` prend la suite.
    func montrerLaCopie() {
        guard chargement == .premier, let lu: Lu<[Candidature]> = session.client.enCache("/candidatures") else { return }
        recue = lu.date
        confirmees = lu.valeur
        candidatures = lu.valeur
        chargement = .pret
    }

    func charger() async {
        let depart = version
        do {
            let flux: AsyncThrowingStream<Lu<[Candidature]>, Error> = session.client.lire("/candidatures", [:])
            for try await lu in flux {
                horsLigne = lu.horsLigne
                // Le cache passe d'abord : il n'écrase ni une liste plus récente, ni un geste en cours.
                guard version == depart, ecritures == 0, lu.date > recue else { continue }
                recue = lu.date
                confirmees = lu.valeur
                withAnimation(chargement == .pret ? .default : nil) {
                    candidatures = lu.valeur
                    chargement = .pret
                }
            }
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
            let erreur = (error as? ErreurSurvol) ?? .illisible
            if chargement != .pret {
                chargement = .echec(erreur)
            } else if erreur != .deconnecte {
                avis = Avis(texte: erreur.phrase, sorte: .echec)
            }
        }
    }

    // MARK: Les gestes

    func changerEtape(_ id: Int, vers etape: EtapeCandidature) {
        guard let avant = candidature(id), avant.stage != etape else { return }
        remplacer(avant.deplacee(vers: etape, le: Paris.jour(Date())), CorpsCandidature(stage: etape))
        avis = Avis(
            texte: "Déplacée dans « \(etape.titre) »",
            action: Avis.Action(titre: "Annuler") { [weak self] in
                // Le serveur a pu remplir une date avec l'étape : on rend aussi les dates d'avant.
                self?.remplacer(avant, CorpsCandidature(
                    stage: avant.stage, sent_on: avant.sent_on?.description ?? "", answered_on: avant.answered_on?.description ?? ""
                ))
            }
        )
    }

    func supprimer(_ id: Int) {
        withAnimation { candidatures.removeAll { $0.id == id } }
        let client = session.client
        envoyer(id, appel: {
            try await client.supprimer("/candidatures/\(id)")
            return nil
        }, reessayer: { [weak self] in self?.supprimer(id) })
    }

    /// Crée (`candidature` absente) ou modifie. Rend l'erreur à montrer dans la feuille, où la saisie reste.
    func enregistrer(_ corps: CorpsCandidature, _ candidature: Candidature?) async -> ErreurSurvol? {
        await file?.value
        do {
            let rendue: Candidature = if let candidature {
                try await session.client.ecrire(.patch, "/candidatures/\(candidature.id)", corps)
            } else {
                try await session.client.ecrire(.post, "/candidatures", corps)
            }
            version += 1
            confirmer(rendue, rendue.id)
            if ecritures == 0 { withAnimation { candidatures = confirmees } }
            Task { await charger() }
            return nil
        } catch {
            session.noter(error)
            return (error as? ErreurSurvol) ?? .illisible
        }
    }

    // MARK: La file d'écritures

    private func remplacer(_ apres: Candidature, _ corps: CorpsCandidature) {
        guard let i = candidatures.firstIndex(where: { $0.id == apres.id }) else { return }
        withAnimation { candidatures[i] = apres }
        let client = session.client
        envoyer(apres.id, appel: {
            try await client.ecrire(.patch, "/candidatures/\(apres.id)", corps)
        }, reessayer: { [weak self] in self?.remplacer(apres, corps) })
    }

    /// `appel` rend la candidature à jour, ou rien si elle est supprimée.
    private func envoyer(
        _ id: Int,
        appel: @escaping @Sendable () async throws -> Candidature?,
        reessayer: @escaping @MainActor () -> Void
    ) {
        version += 1
        ecritures += 1
        let precedente = file
        file = Task {
            await precedente?.value
            let resultat: Result<Candidature?, any Error>
            do { resultat = .success(try await appel()) } catch { resultat = .failure(error) }
            ecritures -= 1
            switch resultat {
            case .success(let rendue):
                confirmer(rendue, id)
            case .failure(let erreur):
                session.noter(erreur)
                montrer((erreur as? ErreurSurvol) ?? .illisible, reessayer: reessayer)
            }
            // Un autre geste attend : la dernière réponse dira l'état final.
            guard ecritures == 0 else { return }
            withAnimation { candidatures = confirmees }
            await charger()
        }
    }

    private func confirmer(_ rendue: Candidature?, _ id: Int) {
        guard let rendue else { return confirmees.removeAll { $0.id == id } }
        if let i = confirmees.firstIndex(where: { $0.id == id }) {
            confirmees[i] = rendue
        } else {
            confirmees.insert(rendue, at: 0)
        }
    }

    private func montrer(_ erreur: ErreurSurvol, reessayer: @escaping @MainActor () -> Void) {
        switch erreur {
        case .deconnecte:
            return
        case .horsLigne, .indisponible:
            avis = Avis(texte: erreur.phrase, sorte: .echec, action: Avis.Action(titre: "Réessayer", faire: reessayer))
        default:
            avis = Avis(texte: erreur.phrase, sorte: .echec)
        }
    }
}

extension EtapeCandidature {
    var titre: String {
        switch self {
        case .to_send: "À envoyer"
        case .sent: "Envoyée"
        case .interview: "Entretien"
        case .answered: "Réponse"
        }
    }

    var symbole: String {
        switch self {
        case .to_send: "tray"
        case .sent: "paperplane"
        case .interview: "person.2"
        case .answered: "envelope.open"
        }
    }

    /// Le geste du bord gauche ; la dernière étape n'en a pas.
    var suivante: EtapeCandidature? {
        switch self {
        case .to_send: .sent
        case .sent: .interview
        case .interview: .answered
        case .answered: nil
        }
    }
}
