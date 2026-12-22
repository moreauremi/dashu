// Révisions, Minuteur et l'interrupteur des modules, en mode d'essai (voir TransportEssai).
#if DEBUG
import Foundation

struct ModulesEssai {
    var paquets: [Paquet]
    var fiches: [Fiche]
    /// La dernière réponse de chaque fiche (`seen_at`) ; absente : 0.
    var vues: [Int: Int] = [:]
    var compteur: Compteur?
    var seances = 0
}

extension Etat {
    /// `nil` : la route n'est pas à nous. Un module éteint rend 404, comme le serveur.
    mutating func repondreModules(_ methode: String, _ seg: [String], _ query: [String: String], _ corps: [String: Any],
                                  maintenant: Date) throws -> (Int, Data)? {
        if methode == "PUT", seg.count == 3, seg[0] == "settings", seg[1] == "modules" {
            return try reglerModule(seg[2], allume: corps["enabled"] as? Bool ?? false)
        }
        guard let tete = seg.first, tete == "revisions" || tete == "minuteur" else { return nil }
        guard try !coupes().contains(tete) else {
            throw ErreurEssai(code: 404, message: "module coupé pour ce compte (Réglages › Modules)")
        }
        if tete == "minuteur" { return try minuteur(methode, seg.dropFirst().first, corps, maintenant) }
        return try revisions(methode, Array(seg.dropFirst()), query, corps, maintenant)
    }

    private func json<T: Encodable>(_ v: T, _ code: Int = 200) throws -> (Int, Data) { (code, try JSONEncoder().encode(v)) }

    private func moi() throws -> Moi { try JSONDecoder().decode(Moi.self, from: fixes["/moi"] ?? Data()) }
    private func coupes() throws -> [String] { try moi().modules_coupes }

    private mutating func reglerModule(_ id: String, allume: Bool) throws -> (Int, Data) {
        var coupes = try coupes().filter { $0 != id }
        if !allume { coupes.append(id) }
        // Le JSON tel quel : `Moi` ne porte pas tous les champs (`a_mot_de_passe` sert à l'écran Compte).
        var moi = try JSONSerialization.jsonObject(with: fixes["/moi"] ?? Data()) as? [String: Any] ?? [:]
        moi["modules_coupes"] = coupes
        fixes["/moi"] = try JSONSerialization.data(withJSONObject: moi)
        return try json(["modules_coupes": coupes])
    }

    // MARK: Révisions

    /// Le paquet avec ses compteurs du jour.
    private func compte(_ paquet: Paquet, _ aujourdhui: Jour) -> Paquet {
        var p = paquet
        let siennes = modules.fiches.filter { $0.deck == p.id }
        p.cards = siennes.count
        p.due = siennes.count { $0.step != nil && Self.due($0, aujourdhui) }
        p.new = siennes.count { $0.step == nil }
        return p
    }

    private static func due(_ f: Fiche, _ aujourdhui: Jour) -> Bool { f.due_on.map { $0.numero <= aujourdhui.numero } ?? true }

    private func indexPaquet(_ id: Int?) throws -> Int {
        guard let i = modules.paquets.firstIndex(where: { $0.id == id }) else { throw ErreurEssai(code: 404, message: "paquet introuvable") }
        return i
    }

    private func indexFiche(_ id: Int?) throws -> Int {
        guard let i = modules.fiches.firstIndex(where: { $0.id == id }) else { throw ErreurEssai(code: 404, message: "fiche introuvable") }
        return i
    }

    private mutating func revisions(_ methode: String, _ seg: [String], _ query: [String: String], _ corps: [String: Any],
                                    _ maintenant: Date) throws -> (Int, Data)? {
        let aujourdhui = Paris.jour(maintenant)
        let id = seg.count > 1 ? Int(seg[1]) : nil
        let visibles = modules.paquets.filter { query["space"] == nil || $0.space == query["space"] }

        switch (methode, seg.first, seg.count > 2 ? seg[2] : nil) {
        case ("GET", "decks", nil):
            return try json(visibles.map { compte($0, aujourdhui) })
        case ("POST", "decks", nil):
            guard let nom = corps["name"] as? String, !nom.isEmpty, let espace = corps["space"] as? String else {
                throw ErreurEssai(code: 400, message: "Donne un nom au paquet.")
            }
            let paquet = Paquet(id: (modules.paquets.map(\.id).max() ?? 0) + 1, name: nom, space: espace, cards: 0, due: 0, new: 0, can_manage: true)
            modules.paquets.append(paquet)
            return try json(paquet, 201)
        case ("PATCH", "decks", nil):
            let i = try indexPaquet(id)
            if let nom = corps["name"] as? String { modules.paquets[i].name = nom }
            if let espace = corps["space"] as? String { modules.paquets[i].space = espace }
            return try json(compte(modules.paquets[i], aujourdhui))
        case ("DELETE", "decks", nil):
            modules.paquets.remove(at: try indexPaquet(id))
            modules.fiches.removeAll { $0.deck == id }
            return (204, Data())
        case ("GET", "decks", "cards"):
            _ = try indexPaquet(id)
            return try json(modules.fiches.filter { $0.deck == id })
        case ("POST", "decks", "cards"):
            let paquet = modules.paquets[try indexPaquet(id)]
            let fiche = Fiche(id: (modules.fiches.map(\.id).max() ?? 0) + 1, deck: paquet.id, question: corps["question"] as? String ?? "",
                              answer: corps["answer"] as? String ?? "", step: nil, due_on: nil)
            modules.fiches.append(fiche)
            return try json(fiche, 201)
        case ("PATCH", "cards", nil):
            let i = try indexFiche(id)
            if let q = corps["question"] as? String { modules.fiches[i].question = q }
            if let r = corps["answer"] as? String { modules.fiches[i].answer = r }
            return try json(modules.fiches[i])
        case ("DELETE", "cards", nil):
            modules.fiches.remove(at: try indexFiche(id))
            return (204, Data())
        case ("POST", "cards", "answer"):
            let i = try indexFiche(id)
            let fiche = modules.fiches[i]
            guard corps["seen_at"] as? Int ?? 0 == modules.vues[fiche.id] ?? 0 else { return try json(["recorded": false]) }
            let sait = corps["known"] as? Bool ?? false
            let etape = sait ? min(5, (fiche.step ?? 0) + 1) : 0
            modules.fiches[i].step = etape
            modules.fiches[i].due_on = aujourdhui.ajouter(jours: [0, 1, 3, 7, 14, 30][etape])
            // Deux réponses dans la même seconde restent distinctes.
            modules.vues[fiche.id] = max(Int(maintenant.timeIntervalSince1970), (modules.vues[fiche.id] ?? 0) + 1)
            return try json(["recorded": true])
        case ("GET", "session", nil):
            let paquets = Dictionary(visibles.map { ($0.id, $0.name) }, uniquingKeysWith: { premier, _ in premier })
            let dues = modules.fiches.filter { paquets[$0.deck] != nil && Self.due($0, aujourdhui) }
            return try json(SeanceRevisions(due: dues.count { $0.step != nil }, new: dues.count { $0.step == nil }, cards: dues.map {
                FicheSeance(id: $0.id, deck: paquets[$0.deck] ?? "", question: $0.question, answer: $0.answer, seen_at: modules.vues[$0.id] ?? 0)
            }))
        default:
            return nil
        }
    }

    // MARK: Minuteur

    private mutating func minuteur(_ methode: String, _ action: String?, _ corps: [String: Any], _ maintenant: Date) throws -> (Int, Data)? {
        // `done` ne change pas la séance : la voici à cette heure.
        let courant = modules.compteur?.apres(.done, a: maintenant)
        if methode == "GET" { return try action == nil ? json(EtatMinuteur(session: courant?.seance)) : nil }
        if action == "start" {
            guard courant == nil || courant?.seance.phase == .pause else { throw ErreurEssai(code: 409, message: "Une séance est déjà en cours.") }
            let tache = corps["task_id"] as? Int
            modules.seances += 1
            modules.compteur = Compteur.depart(
                id: modules.seances, tache: tache, titre: taches.first { $0.id == tache }?.title ?? "",
                minutes: corps["minutes"] as? Int ?? 25, pause: corps["break_minutes"] as? Int ?? 5, a: maintenant
            )
        } else {
            guard let action, let geste = GesteMinuteur(rawValue: action) else { return nil }
            guard let courant else { throw ErreurEssai(code: 404, message: "séance ou tâche introuvable") }
            if geste == .done {
                guard let i = taches.firstIndex(where: { $0.id == courant.seance.task_id }) else {
                    throw ErreurEssai(code: 404, message: "séance ou tâche introuvable")
                }
                taches[i].status = .done
                taches[i].done = true
                taches[i].done_at = Horodatage(date: maintenant)
            }
            modules.compteur = courant.apres(geste, a: maintenant)
        }
        return try json(EtatMinuteur(session: modules.compteur?.seance), action == "start" ? 201 : 200)
    }
}
#endif
