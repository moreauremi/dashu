import Observation
import SurvolKit
import SwiftUI

/// Les tâches de tous les espaces. Chaque geste change l'écran tout de suite, puis part au serveur ;
/// un refus remet la tâche comme avant et le dit.
@Observable @MainActor
final class ModeleTaches {
    enum Chargement: Equatable { case premier, pret, echec(ErreurSurvol) }

    /// Ce qu'un geste change sur la copie de l'app.
    typealias Changement = @MainActor (inout Tache) -> Void

    struct Groupe: Identifiable {
        let section: SectionTaches
        let taches: [Tache]
        var id: SectionTaches { section }
    }

    private(set) var taches: [Tache] = []
    private(set) var chargement = Chargement.premier
    private(set) var horsLigne = false
    var avis: Avis?
    /// Change à chaque tâche terminée : le retour haptique.
    private(set) var terminees = 0
    /// Une tâche qu'on vient de cocher reste un instant à sa place, cochée, avant de partir.
    private var restantes: [Int: StatutTache] = [:]
    /// Le serveur ne les a pas : elles attendent « Réessayer », leur texte n'est pas perdu.
    private(set) var nonAjoutees: [NouvelleTache] = []

    @ObservationIgnored private let session: Session
    @ObservationIgnored private let espaces: EspaceActif
    @ObservationIgnored private var recue = Date.distantPast
    /// Les écritures partent une par une, dans l'ordre des gestes.
    @ObservationIgnored private var file: Task<Void, Never>?
    @ObservationIgnored private var enCours: [Int: Int] = [:]
    @ObservationIgnored private var sortie: Task<Void, Never>?
    /// Le dernier numéro provisoire, toujours négatif.
    @ObservationIgnored private var provisoire = 0
    @ObservationIgnored private var ecritures = 0
    /// Compte les écritures depuis le début : une liste demandée avant l'une d'elles est périmée.
    @ObservationIgnored private var version = 0

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
    }

    // MARK: Lire

    func tache(_ id: Int) -> Tache? { taches.first { $0.id == id } }

    func nombre(_ statut: StatutTache) -> Int {
        taches.count { $0.status == statut && espaces.montre($0.space) }
    }

    /// Les tâches d'une colonne, comme sur le site : l'échéance, puis l'heure ; les faites, de la dernière à la première.
    func colonne(_ statut: StatutTache) -> [Tache] {
        let visibles = taches.filter { (restantes[$0.id] ?? $0.status) == statut && espaces.montre($0.space) }
        if statut == .done {
            return visibles.sorted { ($0.done_at?.instant ?? 0, $0.id) > ($1.done_at?.instant ?? 0, $1.id) }
        }
        return visibles.sorted { Self.rang($0) < Self.rang($1) }
    }

    /// Une colonne ouverte, rangée par échéance, sans les sections vides.
    func groupes(_ statut: StatutTache, aujourdhui: Jour) -> [Groupe] {
        let parSection = Dictionary(grouping: colonne(statut)) { section(echeance: $0.due_date, aujourdhui: aujourdhui) }
        return SectionTaches.allCases.compactMap { cas in
            parSection[cas].map { Groupe(section: cas, taches: $0) }
        }
    }

    /// Sans échéance ou sans heure : après les autres.
    private static func rang(_ t: Tache) -> (Int, Int, Int) {
        (t.due_date?.numero ?? .max, t.due_time?.minutes ?? .max, t.id)
    }

    /// L'écran s'ouvre rempli ; `charger` prend la suite.
    func montrerLaCopie() {
        guard chargement == .premier, let lu: Lu<[Tache]> = session.client.enCache("/tasks", ["status": "all"]) else { return }
        recue = lu.date
        taches = lu.valeur
        chargement = .pret
    }

    func charger() async {
        let depart = version
        do {
            let flux: AsyncThrowingStream<Lu<[Tache]>, Error> = session.client.lire("/tasks", ["status": "all"])
            for try await lu in flux {
                horsLigne = lu.horsLigne
                // Le cache passe d'abord : il n'écrase ni une liste plus récente, ni un geste en cours.
                guard version == depart, ecritures == 0, lu.date > recue else { continue }
                recue = lu.date
                withAnimation(chargement == .pret ? .default : nil) {
                    taches = lu.valeur
                    chargement = .pret
                }
            }
            if avis == nil { montrerLesNonAjoutees() }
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

    // MARK: Déplacer, cocher

    func deplacer(_ id: Int, vers statut: StatutTache) {
        guard id > 0, let avant = tache(id), avant.status != statut else { return }
        if statut == .done { retenir(id, dans: avant.status) }
        modifier(id, ModifTache(status: statut)) {
            $0.status = statut
            $0.done = statut == .done
        }
        avis = Avis(
            texte: statut == .done ? "Tâche terminée" : "Déplacée dans « \(statut.titre) »",
            action: Avis.Action(titre: "Annuler") { [weak self] in
                self?.deplacer(id, vers: avant.status)
                self?.avis = nil
            }
        )
    }

    /// Cocher termine ; décocher remet à faire.
    func basculer(_ id: Int) {
        guard id > 0, let tache = tache(id) else { return }
        // Seulement la case : un balayage a déjà le retour d'iOS.
        if !tache.done { terminees += 1 }
        deplacer(id, vers: tache.done ? .todo : .done)
    }

    /// Cochées à la suite, elles partent ensemble après la dernière : la liste ne bouge pas sous le doigt.
    private func retenir(_ id: Int, dans statut: StatutTache) {
        restantes[id] = statut
        sortie?.cancel()
        sortie = Task {
            try? await Task.sleep(for: .milliseconds(1200))
            guard !Task.isCancelled else { return }
            withAnimation(.smooth) { restantes = [:] }
        }
    }

    // MARK: Modifier

    /// `localement` fait sur la copie de l'app ce que `modif` demande au serveur.
    func modifier(_ id: Int, _ modif: ModifTache, _ localement: @escaping Changement) {
        let client = session.client
        ecrire(id, localement, appel: { try await client.ecrire(.patch, "/tasks/\(id)", modif) })
    }

    func cocher(_ sousTache: Int, de id: Int, _ faite: Bool) {
        guard sousTache > 0 else { return }
        let client = session.client
        ecrire(id, { tache in
            guard let i = tache.items.firstIndex(where: { $0.id == sousTache }) else { return }
            tache.items[i].done = faite
        }, appel: { try await client.ecrire(.patch, "/tasks/\(id)/items/\(sousTache)", ["done": faite]) })
    }

    func renommer(_ sousTache: Int, de id: Int, _ titre: String) {
        guard sousTache > 0 else { return }
        let client = session.client
        ecrire(id, { tache in
            guard let i = tache.items.firstIndex(where: { $0.id == sousTache }) else { return }
            tache.items[i].title = titre
        }, appel: { try await client.ecrire(.patch, "/tasks/\(id)/items/\(sousTache)", ["title": titre]) })
    }

    func retirer(_ sousTache: Int, de id: Int) {
        guard sousTache > 0 else { return }
        let client = session.client
        ecrire(id, { tache in
            tache.items.removeAll { $0.id == sousTache }
        }, appel: {
            try await client.supprimer("/tasks/\(id)/items/\(sousTache)")
            return nil
        })
    }

    func ajouterSousTache(_ titre: String, a id: Int) {
        let client = session.client
        provisoire -= 1
        let ligne = SousTache(id: provisoire, title: titre)
        ecrire(id, { $0.items.append(ligne) }, appel: { try await client.ecrire(.post, "/tasks/\(id)/items", ["title": titre]) })
    }

    // MARK: Créer, supprimer

    /// La tâche se montre tout de suite. La valeur rendue finit quand le serveur a répondu ; un échec la range dans
    /// `nonAjoutees`.
    @discardableResult
    func ajouter(_ nouvelle: NouvelleTache) -> Task<Void, Never> {
        provisoire -= 1
        let id = provisoire
        version += 1
        ecritures += 1
        withAnimation { taches.append(Tache(locale: id, nouvelle)) }
        let client = session.client
        let precedente = file
        let envoi = Task {
            await precedente?.value
            do {
                var creee: Tache = try await client.ecrire(.post, "/tasks", nouvelle)
                creee.due_date = nouvelle.due_date
                ecritures -= 1
                // Même place, même texte : seul le numéro change.
                if let i = taches.firstIndex(where: { $0.id == id }) { taches[i] = creee }
                // Sans jour, le serveur met aujourd'hui : « sans échéance » se dit après.
                if nouvelle.due_date == nil { modifier(creee.id, ModifTache(due_date: .nul)) { $0.due_date = nil } }
            } catch {
                ecritures -= 1
                session.noter(error)
                withAnimation { taches.removeAll { $0.id == id } }
                nonAjoutees.append(nouvelle)
                montrerLesNonAjoutees((error as? ErreurSurvol) ?? .illisible)
            }
            if ecritures == 0 { await charger() }
        }
        file = envoi
        return envoi
    }

    func reessayerLesAjouts() {
        let aRefaire = nonAjoutees
        nonAjoutees = []
        for nouvelle in aRefaire { ajouter(nouvelle) }
    }

    private func montrerLesNonAjoutees(_ erreur: ErreurSurvol = .horsLigne) {
        guard let premiere = nonAjoutees.first else { return }
        let quoi = nonAjoutees.count == 1 ? "« \(premiere.title) » n’est pas ajoutée." : "\(nonAjoutees.count) tâches ne sont pas ajoutées."
        avis = Avis(texte: "\(quoi) \(erreur.phrase)", sorte: .echec, action: Avis.Action(titre: "Réessayer") { [weak self] in
            self?.reessayerLesAjouts()
        })
    }

    /// Tout ce qui est parti a eu sa réponse.
    func finirLesEcritures() async { await file?.value }

    func supprimer(_ id: Int) {
        guard id > 0, let i = taches.firstIndex(where: { $0.id == id }) else { return }
        let retiree = taches[i]
        withAnimation { _ = taches.remove(at: i) }
        let client = session.client
        envoyer(id, appel: {
            try await client.supprimer("/tasks/\(id)")
            return nil
        }, echec: { [weak self] in
            guard let self else { return }
            self.taches.insert(retiree, at: min(i, self.taches.count))
        }, reessayer: { [weak self] in
            self?.supprimer(id)
        })
    }

    // MARK: La file d'écritures

    private func ecrire(
        _ id: Int,
        _ localement: @escaping Changement,
        appel: @escaping @Sendable () async throws -> Tache?
    ) {
        guard id > 0, let i = taches.firstIndex(where: { $0.id == id }) else { return }
        let avant = taches[i]
        var apres = avant
        localement(&apres)
        withAnimation { taches[i] = apres }
        envoyer(id, appel: appel, echec: { [weak self] in
            self?.remplacer(avant)
        }, reessayer: { [weak self] in
            self?.ecrire(id, localement, appel: appel)
        })
    }

    private func envoyer(
        _ id: Int,
        appel: @escaping @Sendable () async throws -> Tache?,
        echec: @escaping @MainActor () -> Void,
        reessayer: @escaping @MainActor () -> Void
    ) {
        version += 1
        ecritures += 1
        enCours[id, default: 0] += 1
        let precedente = file
        file = Task {
            await precedente?.value
            let resultat: Result<Tache?, any Error>
            do { resultat = .success(try await appel()) } catch { resultat = .failure(error) }

            ecritures -= 1
            enCours[id, default: 1] -= 1
            // Un autre geste attend sur cette tâche : sa réponse dira l'état final.
            let derniere = enCours[id] == 0
            if derniere { enCours[id] = nil }

            switch resultat {
            case .success(let tache):
                if derniere, let tache {
                    // Une sous-tâche reçoit son vrai numéro : même texte, rien à animer.
                    let pareille = self.tache(id)?.items.map(\.title) == tache.items.map(\.title)
                    withAnimation(pareille ? nil : .default) { remplacer(tache) }
                }
            case .failure(let erreur):
                session.noter(erreur)
                restantes[id] = nil
                if derniere { withAnimation { echec() } }
                montrer((erreur as? ErreurSurvol) ?? .illisible, reessayer: reessayer)
            }
            // La liste du serveur a le dernier mot : tâche suivante d'une répétition, cache, refus.
            if ecritures == 0 { await charger() }
        }
    }

    private func remplacer(_ tache: Tache) {
        guard let i = taches.firstIndex(where: { $0.id == tache.id }) else { return }
        taches[i] = tache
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

extension StatutTache {
    var titre: String {
        switch self {
        case .todo: "À faire"
        case .doing: "En cours"
        case .done: "Fait"
        }
    }

    var symbole: String {
        switch self {
        case .todo: "circle"
        case .doing: "circle.lefthalf.filled"
        case .done: "checkmark.circle"
        }
    }
}

extension PrioriteTache {
    var titre: String {
        switch self {
        case .low: "Basse"
        case .normal: "Normale"
        case .high: "Haute"
        }
    }
}
