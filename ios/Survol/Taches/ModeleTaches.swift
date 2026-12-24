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

    /// La dernière liste du serveur, avec les gestes en cours.
    private var duServeur: [Tache] = []
    private(set) var chargement = Chargement.premier
    private(set) var horsLigne = false
    var avis: Avis?
    /// Change à chaque tâche terminée : le retour haptique.
    private(set) var terminees = 0
    /// Une tâche qu'on vient de cocher reste un instant à sa place, cochée, avant de partir.
    private var restantes: [Int: StatutTache] = [:]
    /// Combien de tâches ce modèle a ajoutées.
    private(set) var ajoutees = 0
    /// La dernière ajoutée, tant que l'écran ne l'a pas montrée. Son numéro est celui d'avant la réponse du serveur : `vrai` le suit.
    @ObservationIgnored private var derniereAjoutee: Int?
    /// Arrivées par `ajouts`, mais que la liste du serveur contient déjà, ou supprimées depuis.
    private var arriveesPassees: Set<Int> = []

    @ObservationIgnored private let session: Session
    @ObservationIgnored private let espaces: EspaceActif
    @ObservationIgnored private let ajouts = AjoutsDeTaches.deLApp
    @ObservationIgnored private var recue = Date.distantPast
    /// Les écritures partent une par une, dans l'ordre des gestes.
    @ObservationIgnored private var file: Task<Void, Never>?
    @ObservationIgnored private var enCours: [Int: Int] = [:]
    @ObservationIgnored private var sortie: Task<Void, Never>?
    /// Le dernier numéro provisoire d'une sous-tâche, toujours négatif.
    @ObservationIgnored private var provisoire = 0
    @ObservationIgnored private var ecritures = 0
    /// Compte les écritures depuis le début : une liste demandée avant l'une d'elles est périmée.
    @ObservationIgnored private var version = 0

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
    }

    // MARK: Lire

    /// Celles du serveur, et celles qu'il n'a pas encore.
    var taches: [Tache] {
        if ajouts.entrees.isEmpty, ajouts.arrivees.isEmpty { return duServeur }
        let connues = Set(duServeur.map(\.id)).union(arriveesPassees)
        let crees = ajouts.numerosCrees
        return duServeur.filter { !crees.contains($0.id) }
            + ajouts.arrivees.map(\.tache).filter { !connues.contains($0.id) }
            + ajouts.entrees.map(\.tache)
    }

    /// Une fiche ouverte pendant l'envoi garde son numéro provisoire : `numeros` donne le vrai.
    func tache(_ id: Int) -> Tache? {
        let id = vrai(id)
        return taches.first { $0.id == id }
    }

    /// Le numéro que porte la tâche maintenant : celui du serveur, une fois qu'il a répondu.
    func vrai(_ id: Int) -> Int { ajouts.numeros[id] ?? id }

    /// Le numéro de la dernière tâche ajoutée, une seule fois : la fermeture de la feuille la montre.
    func prendreLaDerniere() -> Int? {
        defer { derniereAjoutee = nil }
        return derniereAjoutee
    }

    /// Avant d'écrire sur une tâche arrivée depuis la dernière lecture : elle rejoint la liste.
    private func accueillir(_ id: Int) {
        guard !duServeur.contains(where: { $0.id == id }), !arriveesPassees.contains(id),
              let arrivee = ajouts.arrivees.first(where: { $0.tache.id == id }) else { return }
        duServeur.append(arrivee.tache)
    }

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
        duServeur = lu.valeur
        chargement = .pret
        ouvrirLesAjouts()
    }

    func charger() async {
        let depart = version
        let debut = Date()
        ouvrirLesAjouts()
        do {
            let flux: AsyncThrowingStream<Lu<[Tache]>, Error> = session.client.lire("/tasks", ["status": "all"])
            for try await lu in flux {
                horsLigne = lu.horsLigne
                // Le cache passe d'abord : il n'écrase ni une liste plus récente, ni un geste en cours.
                guard version == depart, ecritures == 0, lu.date > recue else { continue }
                recue = lu.date
                withAnimation(chargement == .pret ? .default : nil) {
                    duServeur = lu.valeur
                    chargement = .pret
                    // Une liste demandée après leur arrivée les a, ou elles ont été supprimées ailleurs.
                    if lu.date >= debut { arriveesPassees.formUnion(ajouts.arrivees.filter { $0.date < debut }.map(\.tache.id)) }
                }
            }
            // À part : tirer pour actualiser n'attend pas ces envois.
            Task { await envoyerLesAjouts() }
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
        guard let avant = tache(id), avant.status != statut else { return }
        let id = avant.id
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

    /// Tout ce qui est en retard, d'un geste ; l'heure de chacune reste. « Annuler » rend à chacune son jour.
    func reporter(_ retard: [Tache], au jour: Jour) {
        // Une tâche cochée à l'instant est encore dans la liste : elle ne se reporte pas.
        let avant = retard.filter { !$0.done }.compactMap { tache in tache.due_date.map { (id: tache.id, jour: $0) } }
        guard !avant.isEmpty else { return }
        for tache in avant { dater(tache.id, jour) }
        avis = Avis(
            texte: avant.count == 1 ? "1 tâche reportée à demain" : "\(avant.count) tâches reportées à demain",
            action: Avis.Action(titre: "Annuler") { [weak self] in
                for tache in avant { self?.dater(tache.id, tache.jour) }
            }
        )
    }

    private func dater(_ id: Int, _ jour: Jour) {
        modifier(id, ModifTache(due_date: .valeur(jour))) { $0.due_date = jour }
    }

    /// Cocher termine ; décocher remet à faire.
    func basculer(_ id: Int) {
        guard let tache = tache(id) else { return }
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
        let id = vrai(id)
        if id < 0 {
            withAnimation { ajouts.modifier(id, localement) }
            Task { await envoyerLesAjouts() }
            return
        }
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

    /// Gardée sur l'iPhone, puis montrée, puis envoyée. Faux si elle n'a pas pu être gardée : la feuille le dit et garde le texte.
    func ajouter(_ nouvelle: NouvelleTache) -> Bool {
        ouvrirLesAjouts()
        do {
            derniereAjoutee = try withAnimation { try ajouts.ajouter(nouvelle) }
        } catch { return false }
        ajoutees += 1
        Task { await envoyerLesAjouts() }
        return true
    }

    private func ouvrirLesAjouts() {
        if let moi = espaces.moi { ajouts.ouvrir(compte: moi.id, cles: moi.task_keys ?? false) }
    }

    /// Aussi au retour du réseau, sans ouvrir Tâches (`RacineView`).
    static func envoyerLesAjouts(_ session: Session, _ espaces: EspaceActif) async {
        guard let moi = espaces.moi else { return }
        AjoutsDeTaches.deLApp.ouvrir(compte: moi.id, cles: moi.task_keys ?? false)
        if let erreur = await AjoutsDeTaches.deLApp.envoyer(session.client) { session.noter(erreur) }
    }

    private func envoyerLesAjouts() async {
        let erreur = await ajouts.envoyer(session.client)
        if let erreur { session.noter(erreur) }
        if avis == nil || erreur != nil { direLesBloquees(erreur) }
    }

    func reessayer(_ id: Int? = nil) {
        ajouts.reessayer(id)
        Task { await envoyerLesAjouts() }
    }

    /// Celles qui attendent le réseau portent leur marque dans la liste ; celles-ci demandent un choix.
    private func direLesBloquees(_ erreur: ErreurSurvol?) {
        guard let premiere = ajouts.bloquees.first else { return }
        let texte = if ajouts.bloquees.count > 1 {
            "\(ajouts.bloquees.count) tâches ne sont peut-être pas arrivées. Regarde ta liste avant de réessayer."
        } else if premiere.etat == .refusee {
            "« \(premiere.tache.title) » n’est pas ajoutée. \(erreur?.phrase ?? "")"
        } else {
            "« \(premiere.tache.title) » est peut-être déjà ajoutée. Regarde ta liste avant de réessayer."
        }
        avis = Avis(texte: texte, sorte: .echec, action: Avis.Action(titre: "Réessayer") { [weak self] in self?.reessayer() })
    }

    func supprimer(_ id: Int) {
        let id = vrai(id)
        let client = session.client
        if id < 0 {
            let connue = withAnimation(.default) { ajouts.supprimer(id) }
            guard let numero = connue else { return }
            Task { do { try await client.supprimer("/tasks/\(numero)") } catch { session.noter(error) } }
            return
        }
        accueillir(id)
        guard let i = duServeur.firstIndex(where: { $0.id == id }) else { return }
        let retiree = duServeur[i]
        withAnimation {
            _ = duServeur.remove(at: i)
            arriveesPassees.insert(id)
        }
        envoyer(id, appel: {
            try await client.supprimer("/tasks/\(id)")
            return nil
        }, echec: { [weak self] in
            guard let self else { return }
            self.duServeur.insert(retiree, at: min(i, self.duServeur.count))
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
        accueillir(id)
        guard let i = duServeur.firstIndex(where: { $0.id == id }) else { return }
        let avant = duServeur[i]
        var apres = avant
        localement(&apres)
        withAnimation { duServeur[i] = apres }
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
        guard let i = duServeur.firstIndex(where: { $0.id == tache.id }) else { return }
        duServeur[i] = tache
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

extension AjoutsDeTaches {
    /// Avec les brouillons : « Se déconnecter » efface leur dossier.
    static let deLApp = AjoutsDeTaches(dossier: Brouillons.deLApp.dossier)
}
