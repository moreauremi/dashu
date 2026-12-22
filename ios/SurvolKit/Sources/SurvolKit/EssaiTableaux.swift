// Développement et tests seulement : les tableaux du mode `-essai`, en mémoire. Le dessin est une page à part (`PageTableauEssai`).
#if DEBUG
import Foundation

struct TableauxEssai {
    /// Aucun tant qu'on ne les a pas demandés : leurs dates partent du premier appel.
    var tous: [Tableau]?
    var jetes: [Int: (tableau: Tableau, date: Horodatage)] = [:]
}

extension Etat {
    /// `nil` : la route n'est pas une route des tableaux.
    mutating func repondreTableaux(_ methode: String, _ seg: [String], _ query: [String: String], _ corps: [String: Any],
                                   maintenant: Date) throws -> (Int, Data)? {
        func json<T: Encodable>(_ v: T, _ code: Int = 200) throws -> (Int, Data) { (code, try JSONEncoder().encode(v)) }
        func ilYA(_ heures: Double) -> Horodatage { Horodatage(date: maintenant.addingTimeInterval(-heures * 3600)) }
        if tableaux.tous == nil {
            tableaux.tous = [
                Tableau(id: 1, title: "Plan du réseau", space: "ecole", updated_at: ilYA(1)),
                Tableau(id: 2, title: "Idées pour le projet", space: "perso", updated_at: ilYA(30)),
            ]
        }
        var tous = tableaux.tous ?? []
        defer { tableaux.tous = tous }

        if methode == "POST", seg.count == 4, seg[0] == "trash", seg[1] == "tableau", seg[3] == "restore" {
            guard let id = Int(seg[2]), let garde = tableaux.jetes.removeValue(forKey: id) else { throw ErreurEssai(code: 404, message: "tableau introuvable") }
            tous.append(garde.tableau)
            return (200, Data("{}".utf8))
        }
        guard seg.first == "tableaux" else { return nil }
        guard try !coupes().contains("tableaux") else {
            throw ErreurEssai(code: 404, message: "module coupé pour ce compte (Réglages › Modules)")
        }
        let titre = (corps["title"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        switch (methode, seg.count) {
        case ("GET", 1):
            return try json(tous.filter { query["space"] == nil || $0.space == query["space"] }.sorted { $0.updated_at > $1.updated_at })
        case ("POST", 1):
            guard let espace = corps["space"] as? String else { throw ErreurEssai(code: 400, message: "space est obligatoire") }
            let id = max(tous.map(\.id).max() ?? 0, tableaux.jetes.keys.max() ?? 0) + 1
            let neuf = Tableau(id: id, title: titre.isEmpty ? "Sans titre" : titre, space: espace, updated_at: Horodatage(date: maintenant))
            tous.append(neuf)
            return try json(neuf, 201)
        default:
            break
        }
        guard seg.count == 2, let i = tous.firstIndex(where: { $0.id == Int(seg[1]) }) else { throw ErreurEssai(code: 404, message: "tableau introuvable") }
        switch methode {
        case "PATCH":
            tous[i].title = titre.isEmpty ? "Sans titre" : String(titre.prefix(200))
            tous[i].updated_at = Horodatage(date: maintenant)
            return try json(tous[i])
        case "DELETE":
            let jete = tous.remove(at: i)
            tableaux.jetes[jete.id] = (jete, Horodatage(date: maintenant))
            return (204, Data())
        default:
            return nil
        }
    }
}
#endif
