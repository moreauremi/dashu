// L'heure de Paris, calculée avec la règle européenne : heure d'été du dernier dimanche de mars
// au dernier dimanche d'octobre, à 01:00 UTC. Pas de base de fuseaux : même résultat partout.
// raccourci : la règle est écrite en dur, à revoir si l'Union européenne la change.

import Foundation

public enum Paris {
    /// Secondes à ajouter à l'UTC à cet instant : 3600 (hiver) ou 7200 (été).
    public static func decalage(instant: Int) -> Int {
        let annee = Jour(numero: (instant - (instant % 86_400 + 86_400) % 86_400) / 86_400).annee
        return instant >= bascule(annee, mois: 3) && instant < bascule(annee, mois: 10) ? 7200 : 3600
    }

    /// Le jour qu'il est à Paris à cet instant.
    public static func jour(_ date: Date) -> Jour { Horodatage(date: date).jour }

    /// Minuit à Paris au début de ce jour. Une heure qui n'existe pas (mars) avance d'une heure,
    /// une heure qui existe deux fois (octobre) prend la première : comme le serveur.
    public static func debut(_ jour: Jour, heure: Heure = Heure(heure: 0, minute: 0)!) -> Date {
        Date(timeIntervalSince1970: TimeInterval(instant(jour, heure)))
    }

    /// Durée du jour en secondes : 82 800 le jour du passage à l'heure d'été, 90 000 à celui d'hiver.
    public static func duree(_ jour: Jour) -> Int {
        instant(jour.ajouter(jours: 1), Heure(heure: 0, minute: 0)!) - instant(jour, Heure(heure: 0, minute: 0)!)
    }

    static func instant(_ jour: Jour, _ heure: Heure) -> Int {
        let local = jour.numero * 86_400 + heure.minutes * 60
        for d in [7200, 3600] where decalage(instant: local - d) == d { return local - d }
        guard let suivante = Heure(heure: heure.heure + 1, minute: heure.minute) else { return local - 3600 }
        return instant(jour, suivante) // heure absente
    }

    /// Instant UTC du passage, dernier dimanche du mois à 01:00 UTC.
    private static func bascule(_ annee: Int, mois: Int) -> Int {
        let fin = Jour(annee: annee, mois: mois, jour: 31)!
        return fin.ajouter(jours: -(fin.jourDeSemaine % 7)).numero * 86_400 + 3600
    }
}
