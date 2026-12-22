// Ce qui vient ensuite, dit en une phrase (Siri, raccourci de l'icône), et la période de l'agenda à lire pour cela.

import Foundation

extension Jour {
    private static let semaineEnLettres = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"]

    /// « aujourd’hui », « demain », « jeudi » dans la semaine, puis « jeudi 14/01 ».
    public func quand(depuis aujourdhui: Jour) -> String {
        let nom = Self.semaineEnLettres[jourDeSemaine - 1]
        switch aujourdhui.jours(jusqua: self) {
        case 0: return "aujourd’hui"
        case 1: return "demain"
        case 2...6: return nom
        default: return "\(nom) " + String(format: "%02d/%02d", jour, mois)
        }
    }
}

extension Evenement {
    /// La matière, ou le titre entier quand le flux n'en donne pas.
    public var nomCourt: String { subject.isEmpty ? title : subject }
}

extension Agenda {
    /// Les grilles de mois qui couvrent les `jours` prochains jours. Ce sont celles que l'écran Agenda demande déjà :
    /// mêmes adresses, donc même cache.
    public static func grilles(depuis jour: Jour, jours: Int = 14) -> [(debut: Jour, fin: Jour)] {
        let premier = jour.ajouter(jours: 1 - jour.jour)
        // Le 1er plus 31 jours tombe toujours dans le mois suivant.
        let bornes = [premier, premier.ajouter(jours: 31)].map { mois in
            let grille = grilleDuMois(contenant: mois)
            return (debut: grille[0], fin: grille[41])
        }
        return bornes[0].fin >= jour.ajouter(jours: jours) ? [bornes[0]] : bornes
    }

    public static func phrase(parmi evenements: [Evenement], maintenant: Date) -> String {
        guard let prochain = prochainCours(parmi: evenements, maintenant: maintenant) else {
            return "Rien à heure fixe dans les deux prochaines semaines."
        }
        let cours = prochain.evenement
        let lieu = cours.location.isEmpty ? "" : " (\(cours.location))"
        switch prochain.etat {
        case .enCours:
            return "\(cours.nomCourt), en ce moment, jusqu’à \(cours.end.heure)\(lieu)."
        case .dans:
            let quand = cours.start.jour.quand(depuis: Paris.jour(maintenant))
            return "\(cours.nomCourt), \(quand) à \(cours.start.heure)\(lieu)."
        }
    }
}
