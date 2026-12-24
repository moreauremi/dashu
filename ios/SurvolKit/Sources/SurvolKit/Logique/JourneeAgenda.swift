// Agenda : jours couverts, chevauchements, grille du mois, prochain cours.

import Foundation

extension Evenement {
    /// Minuit à minuit : un événement de 8 h à 10 h le 22 appartient au 22 ; un « journée entière » du 22 au 24
    /// (fin exclusive) couvre le 22 et le 23 ; un événement qui passe minuit couvre les deux jours.
    public func jours() -> [Jour] {
        let premier = start.jour
        guard end > start else { return [premier] }
        // La fin est exclusive : une seconde avant elle, on est encore dans le dernier jour couvert.
        let dernier = Horodatage(instant: end.instant - 1, decalage: end.decalage).jour
        return (0...max(0, premier.jours(jusqua: dernier))).map { premier.ajouter(jours: $0) }
    }

    public func couvre(_ jour: Jour) -> Bool { jours().contains(jour) }

    /// Une journée entière, ou ce qui y ressemble : certains agendas écrivent un congé « 00:00 à 23:59 », ou sur
    /// plusieurs jours, sans le dire « journée entière ». Ce n'est pas ce qui vient « ensuite ».
    public var occupeLaJournee: Bool { all_day || end.instant - start.instant >= 20 * 3600 }

    /// Un devoir à rendre : le serveur donne une minute à ce qui n'a pas de durée (`INSTANT_SECONDS`, src/time.rs).
    public var sansDuree: Bool { !all_day && end.instant - start.instant <= 60 }

    /// Ses heures, vues d'un des jours qu'il couvre : « 09:00 – 17:30 », « dès 09:00 » s'il continue le lendemain,
    /// « jusqu’à 17:00 » le dernier jour. Rien s'il prend toute la journée.
    public func heures(le jour: Jour) -> String? {
        guard !all_day else { return nil }
        switch (start.jour < jour, (jours().last ?? jour) > jour) {
        case (false, false): return sansDuree ? "\(start.heure)" : "\(start.heure) – \(end.heure)"
        case (false, true): return "dès \(start.heure)"
        case (true, false): return "jusqu’à \(end.heure)"
        case (true, true): return nil
        }
    }

    /// Minutes d'horloge : un changement d'heure ne compte pas, comme dans la grille.
    fileprivate var dureeAffichee: Int {
        start.jour.jours(jusqua: end.jour) * 1440 + end.heure.minutes - start.heure.minutes
    }
}

/// Les événements d'un jour : l'en-tête (la journée entière, puis les longs), et les autres par heure de début.
public struct JourneeAgenda: Sendable {
    public let jour: Jour
    public let enTete: [Evenement]
    public let horaires: [EvenementPlace]
    /// Les heures que montre la grille, de 0 à 24.
    public let plage: ClosedRange<Int>
}

/// Un événement horaire et sa place dans la journée : minutes depuis minuit (coupées aux bornes du jour),
/// colonne et nombre de colonnes du paquet d'événements qui se chevauchent.
public struct EvenementPlace: Sendable {
    public let evenement: Evenement
    public let debut: Int
    public let fin: Int
    public let colonne: Int
    public let colonnes: Int
    /// Combien de colonnes il occupe : il s'étend sur celles qui sont libres à sa droite.
    public let largeur: Int
}

public enum Agenda {
    /// Au plus 6 colonnes côte à côte. Le site s'arrête à 4 et superpose les suivants ; au doigt, un événement caché
    /// sous un autre ne s'ouvre pas.
    static let colonnesMax = 6
    /// Un événement plus court qu'un quart d'heure occupe un quart d'heure pour le placement.
    static let dureeMin = 15
    /// Dès 7 heures, un événement va dans l'en-tête : il remplirait la grille. Un jour couvert en entier en fait partie.
    static let dureeEnTete = 7 * 60
    static let heuresParDefaut = 8...18
    static let heuresMin = 6

    /// Le même cours lu deux fois (deux mois voisins, un flux qui le répète) ne compte qu'une fois : une liste veut des
    /// identifiants uniques.
    public static func sansDoublon(_ evenements: [Evenement]) -> [Evenement] {
        var vus = Set<String>()
        return evenements.filter { vus.insert($0.id).inserted }
    }

    public static func journee(_ jour: Jour, parmi evenements: [Evenement]) -> JourneeAgenda {
        let duJour = evenements.filter { $0.couvre(jour) }
        let longs = duJour.filter { !$0.all_day && $0.dureeAffichee >= dureeEnTete }
        let horaires = duJour.filter { !$0.all_day && $0.dureeAffichee < dureeEnTete }
            .map { e -> (Evenement, Int, Int) in
                // Un devoir à rendre à 23:59 garde son quart d'heure dans la grille, au lieu de dépasser sous minuit.
                let debut = e.start.jour < jour ? 0 : min(e.start.heure.minutes, 1440 - dureeMin)
                // Une fin à minuit pile du jour suivant est dans le jour suivant : elle vaut 1440.
                let fin = e.end.jour > jour ? 1440 : e.end.heure.minutes
                return (e, debut, max(fin, debut + dureeMin))
            }
            .sorted { ($0.1, $0.2) < ($1.1, $1.2) }
        let places = placer(horaires)
        return JourneeAgenda(jour: jour, enTete: duJour.filter(\.all_day) + longs, horaires: places, plage: plage(places))
    }

    /// Du premier au dernier événement, une heure de marge de chaque côté, à l'heure ronde ; six heures au moins.
    private static func plage(_ horaires: [EvenementPlace]) -> ClosedRange<Int> {
        guard let debut = horaires.map(\.debut).min(), let fin = horaires.map(\.fin).max() else { return heuresParDefaut }
        let premiere = max(debut / 60 - 1, 0)
        let derniere = min((fin + 59) / 60 + 1, 24)
        let manque = max(heuresMin - (derniere - premiere), 0)
        let depart = min(max(premiere - manque / 2, 0), 24 - heuresMin)
        return depart...max(derniere, depart + heuresMin)
    }

    /// Mêmes règles que `assign_columns` (src/calendar/view.rs) : des paquets d'événements qui se chevauchent de
    /// proche en proche ; chacun prend la première colonne libre ; le paquet est divisé en autant de colonnes.
    static func placer(_ tries: [(Evenement, Int, Int)]) -> [EvenementPlace] {
        var resultat: [EvenementPlace] = []
        var paquet: [(Evenement, Int, Int, Int)] = [] // + colonne
        var finsDeColonnes: [Int] = []
        var finDuPaquet = 0

        func fermer() {
            let n = min(max(finsDeColonnes.count, 1), colonnesMax)
            for (e, d, f, c) in paquet {
                let colonne = min(c, n - 1)
                // La première colonne, à droite, où quelque chose se passe en même temps.
                let bute = paquet.filter { $0.3 > c && $0.1 < f && $0.2 > d }.map { min($0.3, n - 1) }.min() ?? n
                resultat.append(EvenementPlace(evenement: e, debut: d, fin: f, colonne: colonne, colonnes: n, largeur: max(bute - colonne, 1)))
            }
            paquet.removeAll()
            finsDeColonnes.removeAll()
        }

        for (e, d, f) in tries {
            if !paquet.isEmpty, d >= finDuPaquet { fermer() }
            let colonne: Int
            if let libre = finsDeColonnes.firstIndex(where: { $0 <= d }) {
                colonne = libre
                finsDeColonnes[libre] = f
            } else {
                colonne = finsDeColonnes.count
                finsDeColonnes.append(f)
            }
            finDuPaquet = paquet.isEmpty ? f : max(finDuPaquet, f)
            paquet.append((e, d, f, colonne))
        }
        fermer()
        return resultat
    }

    /// Les 42 jours (6 semaines de lundi à dimanche) que montre la grille du mois qui contient `jour`.
    /// 42 jours : sous la limite de 62 jours de `GET /calendar`.
    public static func grilleDuMois(contenant jour: Jour) -> [Jour] {
        let premier = Jour(annee: jour.annee, mois: jour.mois, jour: 1)!
        let debut = premier.lundi
        return (0..<42).map { debut.ajouter(jours: $0) }
    }

    public enum EtatCours: Sendable, Equatable {
        case enCours
        /// Minutes avant le début, arrondies à la minute supérieure.
        case dans(minutes: Int)
    }

    public struct ProchainCours: Sendable {
        public let evenement: Evenement
        public let etat: EtatCours
    }

    /// Ce qui se passe, sinon ce qui vient ensuite : le premier événement horaire pas encore fini, cours ou non.
    public static func prochainCours(parmi evenements: [Evenement], maintenant: Date) -> ProchainCours? {
        let t = Int(maintenant.timeIntervalSince1970.rounded(.down))
        let candidats = evenements
            .filter { !$0.occupeLaJournee && $0.end.instant > t }
            .sorted { ($0.start, $0.end) < ($1.start, $1.end) }
        guard let e = candidats.first else { return nil }
        if e.start.instant <= t { return ProchainCours(evenement: e, etat: .enCours) }
        return ProchainCours(evenement: e, etat: .dans(minutes: minutes(de: maintenant, a: e.start)))
    }

    /// Minutes qui restent avant `fin`, arrondies à la minute supérieure ; 0 si c'est passé.
    public static func minutes(de maintenant: Date, a fin: Horodatage) -> Int {
        max(0, (fin.instant - Int(maintenant.timeIntervalSince1970.rounded(.down)) + 59) / 60)
    }

    public enum JourneeDeCours: Sendable, Equatable { case sansCours, aVenir, finie }

    /// Ce que l'Accueil dit de l'agenda à un instant.
    public struct PointCours: Sendable {
        /// Plusieurs si des cours se chevauchent.
        public let enCours: [Evenement]
        /// Le premier qui n'a pas commencé, aujourd'hui ou un autre jour.
        public let suivant: Evenement?
        public let journee: JourneeDeCours
        /// « En entreprise », un congé : ce qui prend la journée d'aujourd'hui.
        public let touteLaJournee: [Evenement]
    }

    /// Tout ce qui a une heure, comme `prochainCours`.
    public static func pointCours(parmi evenements: [Evenement], maintenant: Date) -> PointCours {
        let t = Int(maintenant.timeIntervalSince1970.rounded(.down))
        let jour = Paris.jour(maintenant)
        let cours = evenements
            .filter { !$0.occupeLaJournee }
            .sorted { ($0.start, $0.end) < ($1.start, $1.end) }
        let duJour = cours.filter { $0.couvre(jour) }
        let resteUnCours = duJour.contains(where: { $0.end.instant > t })
        return PointCours(
            enCours: cours.filter { $0.start.instant <= t && $0.end.instant > t },
            suivant: cours.first(where: { $0.start.instant > t }),
            journee: duJour.isEmpty ? .sansCours : (resteUnCours ? .aVenir : .finie),
            touteLaJournee: evenements.filter { $0.occupeLaJournee && $0.couvre(jour) && $0.end.instant > t }.sorted { ($0.start, $0.end) < ($1.start, $1.end) }
        )
    }

    /// Ce que l'Accueil dit quand il n'y a pas de carte à montrer ; rien quand les cartes et les tâches suffisent.
    /// `point` absent : pas d'agenda ici, ou pas encore lu. `taches` absent : elles ne sont pas encore là.
    public static func phraseDuMoment(_ point: PointCours?, taches: Int?, jour: Jour) -> String? {
        let rien = taches == 0
        // Une journée prise se voit déjà sur sa carte.
        guard let point, point.journee != .aVenir else { return rien ? "Rien à faire aujourd’hui." : nil }
        let reste = taches.map { $0 == 1 ? "1 tâche" : "\($0) tâches" }
        if point.journee == .finie {
            guard let reste else { return "Plus rien à heure fixe aujourd’hui." }
            return rien ? "Ta journée est finie." : "Plus rien à heure fixe aujourd’hui. Reste \(reste)."
        }
        if !point.touteLaJournee.isEmpty { return rien ? "Rien à faire aujourd’hui." : nil }
        guard let reste else { return "Rien à heure fixe aujourd’hui." }
        guard rien else { return "Rien à heure fixe aujourd’hui. \(reste) à faire." }
        return switch jour.jourDeSemaine {
        case 6: "Rien de prévu ce samedi."
        case 7: "Rien de prévu ce dimanche."
        default: "Rien de prévu aujourd’hui."
        }
    }
}
