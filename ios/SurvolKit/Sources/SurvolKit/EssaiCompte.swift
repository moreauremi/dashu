// Développement et tests seulement : le compte du mode `-essai` (§ 2.5), en mémoire.
#if DEBUG
import Foundation

struct CompteEssai {
    var nom = "lina.perrot"
    var modifiableLe: Horodatage?
    var visibilite = CompteSurvol.Visibilite(trouvable: true, photo_annuaire: false, messages_lus: true)
    var retires: Set<String> = []
}

extension Etat {
    /// Le mot de passe que l'essai refuse ; tous les autres passent.
    static let motDePasseFaux = "faux"

    /// `nil` : la route n'est pas une route du compte.
    mutating func repondreCompte(_ methode: String, _ chemin: String, _ corps: [String: Any], longueur: Int,
                                 maintenant: Date) throws -> (Int, Data)? {
        switch "\(methode) \(chemin)" {
        case "GET /compte":
            return try etatDuCompte()
        case "PUT /compte/nom-utilisateur":
            guard compte.modifiableLe == nil else { throw ErreurEssai(code: 400, message: "Tu as changé de nom il y a moins de 30 jours.") }
            guard let nom = corps["nom"] as? String, (3...24).contains(nom.count) else {
                throw ErreurEssai(code: 400, message: "Ce nom est déjà pris ou n'est pas permis.")
            }
            compte.nom = nom.lowercased()
            compte.modifiableLe = Horodatage(date: maintenant.addingTimeInterval(30 * 86_400))
            return try etatDuCompte()
        case "PATCH /compte/visibilite":
            if let v = corps["trouvable"] as? Bool { compte.visibilite.trouvable = v }
            if let v = corps["photo_annuaire"] as? Bool { compte.visibilite.photo_annuaire = v }
            if let v = corps["messages_lus"] as? Bool { compte.visibilite.messages_lus = v }
            return try etatDuCompte()
        case "POST /compte/mot-de-passe":
            guard corps["actuel"] as? String != Self.motDePasseFaux else { throw ErreurEssai(code: 403, message: "Le mot de passe actuel est incorrect.") }
            return (200, Data(#"{"acces":"essai","renouvellement":"essai","expire_dans":3600}"#.utf8))
        case "POST /compte/suppression":
            guard corps["mot_de_passe"] as? String != Self.motDePasseFaux else {
                throw ErreurEssai(code: 403, message: "Mot de passe incorrect : rien n'a été supprimé.")
            }
            return (204, Data())
        case "PUT /settings/avatar":
            guard longueur > 0 else { throw ErreurEssai(code: 400, message: "Aucune image reçue.") }
            reglages.has_avatar = true
            return (204, Data())
        case "DELETE /settings/avatar":
            reglages.has_avatar = false
            return (204, Data())
        case "GET /appareils":
            return (200, try JSONEncoder().encode(appareils(maintenant)))
        case let route where route.hasPrefix("DELETE /appareils/"):
            guard let appareil = appareils(maintenant).first(where: { route == "DELETE /appareils/\($0.id)" }) else {
                throw ErreurEssai(code: 404, message: "introuvable")
            }
            guard !appareil.courant else { throw ErreurEssai(code: 409, message: "C'est ce téléphone : pour le déconnecter, utilise « Se déconnecter ».") }
            compte.retires.insert(appareil.id)
            return (204, Data())
        default:
            return nil
        }
    }

    private func etatDuCompte() throws -> (Int, Data) {
        (200, try JSONEncoder().encode(CompteSurvol(nom_utilisateur: compte.nom, nom_modifiable_le: compte.modifiableLe, visibilite: compte.visibilite)))
    }

    private func appareils(_ maintenant: Date) -> [Appareil] {
        func ilYA(_ heures: Double) -> Horodatage { Horodatage(date: maintenant.addingTimeInterval(-heures * 3600)) }
        return [
            Appareil(id: "app-1", sorte: "telephone", nom: "iPhone", courant: true, cree_le: ilYA(200), vu_le: ilYA(0)),
            Appareil(id: "web-1", sorte: "navigateur", nom: "Safari sur Mac", courant: false, cree_le: ilYA(900), vu_le: ilYA(3)),
            Appareil(id: "web-2", sorte: "navigateur", nom: "Chrome sur Windows", courant: false, cree_le: ilYA(2000), vu_le: ilYA(400)),
        ].filter { !compte.retires.contains($0.id) }
    }
}
#endif
