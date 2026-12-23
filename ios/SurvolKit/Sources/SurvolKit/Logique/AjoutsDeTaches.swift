// Les tâches ajoutées que le serveur n'a pas encore : visibles, modifiables, gardées sur l'iPhone. Un seul objet pour
// toute l'app : deux écrans n'envoient jamais la même tâche deux fois.

import Foundation
import Observation

public struct TacheEnAttente: EnAttente {
    public enum Etat: Codable, Sendable, Equatable {
        /// Le serveur ne l'a pas reçue, c'est sûr : elle part seule au retour du réseau.
        case attente
        /// Partie, sans réponse : le serveur l'a peut-être. Écrit avant l'envoi, donc vrai aussi si l'app est tuée pendant.
        /// Repart seule si elle est `protegee` et que le serveur connaît toujours les clés.
        case partie
        case refusee
        /// Créée sous ce numéro ; il manque l'état, « sans échéance » ou ce qui a changé pendant l'envoi. Se renvoie sans risque.
        case creee(Int)
    }

    public let compte: Int
    /// Son numéro est négatif.
    public var tache: Tache
    public var etat: Etat
    /// La même à chaque essai : le serveur rend la tâche déjà créée au lieu d'en créer une autre.
    var cle = UUID().uuidString
    /// Le serveur connaissait les clés au dernier envoi. Sinon il a ignoré la nôtre, et ne la reconnaîtra jamais.
    var protegee = false
    /// Ce que le serveur a peut-être reçu en premier : c'est cette version que rendra un second envoi, pas la nôtre.
    var premiere: Tache?

    public var nom: String { "tache-\(compte)\(tache.id)" }

    /// Son numéro sur le serveur, s'il l'a déjà.
    var numero: Int? { if case .creee(let id) = etat { id } else { nil } }
}

@Observable @MainActor
public final class AjoutsDeTaches {
    public struct Arrivee: Sendable {
        public let tache: Tache
        public let date: Date
    }

    public enum Marque: Sendable { case enAttente, aReessayer }

    public private(set) var entrees: [TacheEnAttente] = []
    /// Créées depuis l'ouverture de l'app : une liste lue avant ne les a pas.
    public private(set) var arrivees: [Arrivee] = []
    /// Le vrai numéro de celles qui sont arrivées : une fiche ouverte pendant l'envoi le reste.
    public private(set) var numeros: [Int: Int] = [:]
    private var enRoute: Int?
    /// Le serveur connaît les clés d'envoi, maintenant.
    private var cles = false

    @ObservationIgnored private let file: FileEnAttente<TacheEnAttente>
    @ObservationIgnored private let maintenant: () -> Date
    @ObservationIgnored private var compte: Int?
    /// Ne remonte jamais : un numéro repris se confondrait avec une tâche encore en route.
    @ObservationIgnored private var dernier = 0
    @ObservationIgnored private var tournee: Task<ErreurSurvol?, Never>?
    @ObservationIgnored private var encore = false

    public init(dossier: URL, maintenant: @escaping () -> Date = { Date() }) {
        file = FileEnAttente(dossier: dossier)
        self.maintenant = maintenant
    }

    // MARK: Ce qu'on voit

    /// Rien ne se montre ni ne part avant. Le disque a le dernier mot : ce qu'une déconnexion a effacé ne revient pas.
    /// `cles` : `task_keys` de `GET /moi`.
    public func ouvrir(compte: Int, cles: Bool) {
        if cles != self.cles { self.cles = cles }
        if compte == self.compte {
            if entrees.contains(where: { !file.existe($0) }) { entrees.removeAll { !file.existe($0) } }
            return
        }
        self.compte = compte
        entrees = file.toutes(compte: compte).sorted { $0.tache.id > $1.tache.id }
        dernier = min(dernier, entrees.last?.tache.id ?? 0)
        arrivees = []
        numeros = [:]
    }

    /// La session est finie : plus rien ne se montre ni ne part, le compte suivant ne doit pas les voir. Les fichiers restent :
    /// c'est la déconnexion qui les efface, pas une session expirée.
    public func fermer() {
        compte = nil
        cles = false
        entrees = []
        arrivees = []
        numeros = [:]
    }

    /// Celles que le serveur a déjà, mais incomplètes : leur version d'ici se montre à la place de la sienne.
    public var numerosCrees: Set<Int> {
        Set(entrees.compactMap(\.numero))
    }

    /// Rien pendant qu'elle part : avec du réseau, la marque ne ferait que clignoter.
    public func marque(_ id: Int) -> Marque? {
        guard id < 0, id != enRoute, let e = entrees.first(where: { $0.tache.id == id }) else { return nil }
        return bloquee(e) ? .aReessayer : .enAttente
    }

    /// Une déconnexion effacerait du texte que le serveur n'a pas.
    public var vide: Bool { entrees.isEmpty }

    /// Celles qui attendent « Réessayer ».
    public var bloquees: [TacheEnAttente] { entrees.filter { $0.tache.id != enRoute && bloquee($0) } }

    /// Une tâche partie repart seule si le serveur connaissait les clés à son départ, et les connaît encore.
    private func bloquee(_ e: TacheEnAttente) -> Bool { e.etat == .refusee || (e.etat == .partie && !(e.protegee && cles)) }

    // MARK: Les gestes

    /// Écrite sur l'iPhone avant de se montrer. Lève si le compte est inconnu ou si le disque refuse.
    /// Rend son numéro provisoire : `numeros` donne le vrai quand le serveur a répondu.
    @discardableResult
    public func ajouter(_ nouvelle: NouvelleTache) throws -> Int {
        guard let compte else { throw ErreurSurvol.horsLigne }
        dernier -= 1
        let entree = TacheEnAttente(compte: compte, tache: Tache(locale: dernier, nouvelle), etat: .attente)
        try file.garder(entree)
        entrees.append(entree)
        return entree.tache.id
    }

    public func modifier(_ id: Int, _ changement: @MainActor (inout Tache) -> Void) {
        changer(id) { e in
            changement(&e.tache)
            // Corrigée : elle a le droit de repartir.
            if e.etat == .refusee { e.etat = .attente }
        }
    }

    /// Rend le numéro à supprimer aussi sur le serveur, s'il l'a déjà. Encore en route, elle s'y supprime en arrivant.
    public func supprimer(_ id: Int) -> Int? {
        guard let i = entrees.firstIndex(where: { $0.tache.id == id }) else { return nil }
        let e = entrees.remove(at: i)
        file.oublier(e)
        return id == enRoute ? nil : e.numero
    }

    /// La personne l'a demandé : même une tâche peut-être déjà reçue repart.
    public func reessayer(_ id: Int? = nil) {
        for e in bloquees where id == nil || e.tache.id == id { changer(e.tache.id) { $0.etat = .attente } }
    }

    /// Faux si l'entrée n'existe plus, ici ou sur le disque (déconnexion), ou si le disque refuse : rien n'est écrit.
    @discardableResult
    private func changer(_ id: Int, _ changement: (inout TacheEnAttente) -> Void) -> Bool {
        guard let i = entrees.firstIndex(where: { $0.tache.id == id }), file.existe(entrees[i]) else { return false }
        var e = entrees[i]
        changement(&e)
        guard (try? file.garder(e)) != nil else { return false }
        entrees[i] = e
        return true
    }

    // MARK: Envoyer

    /// Envoie ce qui peut partir seul, dans l'ordre. Rend la dernière erreur ; un seul envoi à la fois.
    @discardableResult
    public func envoyer(_ client: ClientAPI) async -> ErreurSurvol? {
        if let tournee {
            encore = true
            return await tournee.value
        }
        let tache = Task {
            var erreur: ErreurSurvol?
            repeat {
                encore = false
                erreur = await faireUnTour(client)
            } while encore
            tournee = nil
            return erreur
        }
        tournee = tache
        return await tache.value
    }

    private func faireUnTour(_ client: ClientAPI) async -> ErreurSurvol? {
        guard let compte else { return nil }
        var vues = Set<Int>()
        var erreur: ErreurSurvol?
        while compte == self.compte {
            let pretes = entrees.filter { !vues.contains($0.tache.id) && !bloquee($0) }
            // Les nouvelles d'abord : si le serveur bute sur une tâche déjà partie ou déjà créée, elles partent quand même.
            guard let e = pretes.first(where: { $0.etat == .attente }) ?? pretes.first else { break }
            let id = e.tache.id
            vues.insert(id)
            enRoute = id
            defer { enRoute = nil }
            do {
                if let numero = e.numero {
                    try await completer(id, numero, client)
                } else {
                    // Pas de trace sur le disque, pas d'envoi : tuée pendant, l'app la renverrait.
                    guard changer(id, {
                        $0.etat = .partie
                        $0.protegee = cles
                        $0.premiere = $0.premiere ?? $0.tache
                    }) else { continue }
                    let creee: Tache = try await client.creer("/tasks", NouvelleTache(e.tache, cle: e.cle))
                    try await arrivee(id, creee, compte, client)
                }
            } catch is EnvoiIncertain {
                return .horsLigne
            } catch let refus as ErreurSurvol {
                erreur = refus
                let creee = entrees.first { $0.tache.id == id }?.numero != nil
                switch refus {
                case .horsLigne, .indisponible, .deconnecte:
                    if !creee {
                        changer(id) {
                            // Rien de neuf n'est arrivé : comme avant cet essai, doute compris.
                            $0.etat = e.etat
                            $0.protegee = e.protegee
                            $0.premiere = e.premiere
                        }
                    }
                    return refus
                case .refus(code: 410, message: _):
                    // Créée par un envoi précédent, puis supprimée ailleurs : elle ne revient pas.
                    erreur = nil
                    _ = supprimer(id)
                default:
                    // Déjà créée : la liste du serveur la montrera telle quelle. Sinon son texte reste ici.
                    if creee {
                        _ = supprimer(id)
                    } else {
                        changer(id) {
                            $0.etat = .refusee
                            // 400 : le texte est refusé, donc la clé n'a jamais servi. Un autre refus ne le dit pas.
                            if case .refus(code: 400, message: _) = refus { $0.premiere = nil } else { $0.premiere = e.premiere }
                        }
                    }
                }
            } catch {
                // Session finie pendant l'envoi : l'issue est inconnue, l'état « partie » le dit déjà.
                return nil
            }
        }
        return erreur
    }

    private func arrivee(_ id: Int, _ creee: Tache, _ compte: Int, _ client: ClientAPI) async throws {
        guard compte == self.compte else { return }
        guard let e = entrees.first(where: { $0.tache.id == id }) else {
            // Supprimée pendant qu'elle partait.
            try await client.supprimer("/tasks/\(creee.id)")
            return
        }
        // Pas changée ici depuis : la version du serveur gagne, même modifiée ailleurs entre-temps. Sans jour, il a mis
        // aujourd'hui ; il ne crée que « à faire ».
        if e.tache == e.premiere, e.tache.status == .todo, e.tache.due_date != nil { return finir(id, creee) }
        guard changer(id, { $0.etat = .creee(creee.id) }) else { return }
        try await completer(id, creee.id, client)
    }

    private func completer(_ id: Int, _ numero: Int, _ client: ClientAPI) async throws {
        while let e = entrees.first(where: { $0.tache.id == id }) {
            let rendue: Tache = try await client.ecrire(.patch, "/tasks/\(numero)", ModifTache(complete: e.tache))
            // Changée encore pendant ce temps : on recommence avec le dernier texte.
            guard let apres = entrees.first(where: { $0.tache.id == id }) else {
                try await client.supprimer("/tasks/\(numero)")
                return
            }
            if apres.tache == e.tache { finir(id, rendue) }
        }
    }

    private func finir(_ id: Int, _ tache: Tache) {
        if let i = entrees.firstIndex(where: { $0.tache.id == id }) { file.oublier(entrees.remove(at: i)) }
        numeros[id] = tache.id
        arrivees.append(Arrivee(tache: tache, date: maintenant()))
    }
}
