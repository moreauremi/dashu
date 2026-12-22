import SurvolKit

/// Le début et la fin d'un événement, dans un même jour (règle du serveur).
struct Creneau: Equatable {
    /// Changer le début garde la durée, tant que la fin tient dans la journée.
    var debut: Heure {
        didSet { fin = Self.heure(debut.minutes + max(fin.minutes - oldValue.minutes, 0)) }
    }
    var fin: Heure

    var valable: Bool { fin > debut }

    /// Aujourd'hui, l'heure ronde qui suit ; un autre jour, 9:00. Une heure chacun.
    static func propose(pour jour: Jour, maintenant: Horodatage) -> Creneau {
        let debut = jour == maintenant.jour ? min(maintenant.heure.heure + 1, 22) * 60 : 9 * 60
        return Creneau(debut: heure(debut), fin: heure(debut + 60))
    }

    /// Une heure, à partir de l'endroit touché dans la grille.
    static func dUneHeure(depuis debut: Heure) -> Creneau { Creneau(debut: debut, fin: heure(debut.minutes + 60)) }

    /// Bornée à 23:59.
    private static func heure(_ minutes: Int) -> Heure {
        let bornees = min(max(minutes, 0), 24 * 60 - 1)
        return Heure(heure: bornees / 60, minute: bornees % 60)!
    }
}
