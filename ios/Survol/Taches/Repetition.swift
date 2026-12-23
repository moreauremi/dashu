import SurvolKit

/// La règle de répétition d'une tâche, dans la forme du serveur (`src/tasks/repeat.rs`).
enum Repetition: Hashable {
    case jamais, chaqueJour, enSemaine
    /// Jours ISO : 1 = lundi … 7 = dimanche. Jamais vide.
    case semaine(Set<Int>)
    /// Le jour du mois ; le 31 devient le dernier jour des mois courts.
    case mois(Int)

    enum Genre: CaseIterable {
        case jamais, chaqueJour, enSemaine, semaine, mois

        var titre: String {
            switch self {
            case .jamais: "Jamais"
            case .chaqueJour: "Chaque jour"
            case .enSemaine: "Du lundi au vendredi"
            case .semaine: "Chaque semaine"
            case .mois: "Chaque mois"
            }
        }
    }

    /// Une règle que l'app ne connaît pas se lit « jamais » : rien ne part au serveur tant qu'on n'y touche pas.
    init(regle: String?) {
        let morceaux = (regle ?? "").split(separator: ":", maxSplits: 1)
        let nombres = morceaux.count == 2 ? morceaux[1].split(separator: ",").compactMap { Int($0) } : []
        let jours = Set(nombres.filter { (1...7).contains($0) })
        switch morceaux.first {
        case "daily": self = .chaqueJour
        case "weekdays": self = .enSemaine
        case "weekly" where !jours.isEmpty: self = .semaine(jours)
        case "monthly" where nombres.count == 1: self = .mois(nombres[0])
        default: self = .jamais
        }
    }

    /// Chaîne vide : ne plus répéter.
    var regle: String {
        switch self {
        case .jamais: ""
        case .chaqueJour: "daily"
        case .enSemaine: "weekdays"
        case .semaine(let jours): "weekly:" + jours.sorted().map(String.init).joined(separator: ",")
        case .mois(let jour): "monthly:\(jour)"
        }
    }

    var genre: Genre {
        switch self {
        case .jamais: .jamais
        case .chaqueJour: .chaqueJour
        case .enSemaine: .enSemaine
        case .semaine: .semaine
        case .mois: .mois
        }
    }

    /// Le genre choisi, calé sur l'échéance de la tâche.
    init(_ genre: Genre, depuis jour: Jour) {
        switch genre {
        case .jamais: self = .jamais
        case .chaqueJour: self = .chaqueJour
        case .enSemaine: self = .enSemaine
        case .semaine: self = .semaine([jour.jourDeSemaine])
        case .mois: self = .mois(jour.jour)
        }
    }

    /// « chaque jour », « lundi, jeudi », « le 31 du mois » ; vide si la tâche ne se répète pas.
    var texte: String {
        switch self {
        case .jamais: ""
        case .chaqueJour: "chaque jour"
        case .enSemaine: "en semaine"
        case .semaine(let jours) where jours.count == 1: "chaque " + jours.map(Jour.nom(iso:)).joined()
        case .semaine(let jours): jours.sorted().map { Jour.nomCourt(iso: $0) }.joined(separator: ", ")
        case .mois(1): "le 1er du mois"
        case .mois(let jour): "le \(jour) du mois"
        }
    }

    /// Dans une puce, à côté de son symbole : « lundi » suffit pour « chaque lundi ».
    var enPuce: String {
        if case .semaine(let jours) = self, jours.count == 1 { jours.map(Jour.nom(iso:)).joined() } else { texte }
    }
}
