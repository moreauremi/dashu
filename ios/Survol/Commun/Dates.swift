import SurvolKit

/// Les dates écrites en français, sans `DateFormatter` : un `Jour` est déjà à l'heure de Paris, et
/// l'app ne parle que français.
extension Jour {
    private static let jours = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"]
    private static let joursCourts = ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."]
    private static let moisLongs = [
        "janvier", "février", "mars", "avril", "mai", "juin",
        "juillet", "août", "septembre", "octobre", "novembre", "décembre",
    ]
    private static let moisCourts = [
        "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc.",
    ]

    /// « lundi »
    var nomDuJour: String { Self.jours[jourDeSemaine - 1] }

    /// « janvier »
    var nomDuMois: String { Self.moisLongs[mois - 1] }

    /// « 11 janvier », « 1er mars »
    var jourEtMois: String { "\(quantieme) \(nomDuMois)" }

    /// « lundi 11 janvier 2027 » : pour VoiceOver.
    var complet: String { "\(nomDuJour) \(jourEtMois) \(annee)" }

    /// « hier », « aujourd’hui », « demain », « jeu. 14 janv. », avec l'année si ce n'est pas celle-ci.
    func relatif(a aujourdhui: Jour) -> String {
        switch aujourdhui.jours(jusqua: self) {
        case -1: return "hier"
        case 0: return "aujourd’hui"
        case 1: return "demain"
        default:
            let court = "\(Self.joursCourts[jourDeSemaine - 1]) \(quantieme) \(Self.moisCourts[mois - 1])"
            return annee == aujourdhui.annee ? court : "\(court) \(annee)"
        }
    }

    private var quantieme: String { jour == 1 ? "1er" : "\(jour)" }
}
