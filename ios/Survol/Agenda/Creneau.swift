import SurvolKit

/// Le début et la fin d'un événement, dans un même jour (règle du serveur).
struct Creneau: Equatable {
    /// Changer le début garde la durée, tant que la fin tient dans la journée.
    var debut: Heure {
        didSet { fin = Self.heure(debut.minutes + max(fin.minutes - oldValue.minutes, 0)) }
    }
    var fin: Heure

    var valable: Bool { fin > debut }

    /// En minutes d'horloge.
    var duree: Int { fin.minutes - debut.minutes }

    /// Le même début, une autre durée ; rien si la fin passait minuit.
    func durant(_ minutes: Int) -> Creneau? {
        debut.minutes + minutes < 24 * 60 ? Creneau(debut: debut, fin: Self.heure(debut.minutes + minutes)) : nil
    }

    /// Le même, posé au quart d'heure le plus proche de `minute`. Sa place d'origine reste un cran, même à 10:10.
    func pose(a minute: Int) -> Creneau {
        guard abs(minute - debut.minutes) > 7 else { return self }
        let quart = (max(minute, 0) + 7) / 15 * 15
        let dernier = (24 * 60 - 1 - duree) / 15 * 15
        return decale(de: min(quart, dernier) - debut.minutes) ?? self
    }

    /// Plus tôt ou plus tard, durée gardée ; rien s'il sortait de la journée.
    func decale(de pas: Int) -> Creneau? {
        let nouveau = debut.minutes + pas
        guard nouveau >= 0, nouveau + duree < 24 * 60 else { return nil }
        return Creneau(debut: Self.heure(nouveau), fin: Self.heure(nouveau + duree))
    }

    /// Au passage à l'heure d'été, 2:00 à 2:59 n'existe pas : le serveur avancerait chaque bout, et la durée changerait.
    func existe(le jour: Jour) -> Bool {
        [debut, fin].allSatisfy { Horodatage(date: Paris.debut(jour, heure: $0)).heure == $0 }
    }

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

extension Evenement {
    /// Ce qui se déplace : un événement à soi, avec ses heures, dans un seul jour. Un cours importé ne bouge jamais.
    var creneauDeplacable: Creneau? {
        guard event != nil, !all_day, start.jour == end.jour, end.heure > start.heure else { return nil }
        return Creneau(debut: start.heure, fin: end.heure)
    }
}
