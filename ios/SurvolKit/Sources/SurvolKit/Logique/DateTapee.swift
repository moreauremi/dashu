// « Rendre le TP demain 14h » : le jour et l'heure compris dans un titre, pour les proposer. Mêmes jours que la barre de
// commandes du site (`parse_day`, src/commands/mod.rs) : « lundi » est le prochain, jamais aujourd'hui. Deux écarts, car
// ici c'est une phrase et une échéance : les mots s'écrivent en entier (« mar », « sam » sont aussi des mots), et une date
// déjà passée désigne la prochaine (le mois ou l'année qui suit).

import Foundation

public struct DateTapee: Sendable, Equatable {
    /// La phrase sans la date : le titre de la tâche. Jamais vide.
    public let titre: String
    public let jour: Jour
    public let heure: Heure?

    /// `nil` : rien de sûr dans la phrase, il n'y a rien à proposer.
    public init?(_ phrase: String, aujourdhui: Jour, maintenant: Heure) {
        let mots = phrase.split(whereSeparator: \.isWhitespace).map(Mot.init)
        let jours = Self.parcourir(mots) { Self.jour(mots, $0, aujourdhui) }
        let heures = Self.parcourir(mots) { Self.heure(mots, $0) }
        // Le dernier dit gagne : « Préparer lundi pour mardi » est à rendre mardi.
        let jour = jours.last, heure = heures.last
        guard jour != nil || heure != nil else { return nil }

        // Une heure seule : aujourd'hui si elle est encore à venir, sinon demain.
        self.jour = jour?.valeur ?? (heure!.valeur > maintenant ? aujourdhui : aujourdhui.ajouter(jours: 1))
        self.heure = heure?.valeur

        var retires = Set<Int>()
        for place in [jour?.place, heure?.place].compactMap({ $0 }) {
            // « demain matin » : l'heure n'est pas dite, le titre garde les deux mots.
            if place.upperBound < mots.count, Self.moments.contains(mots[place.upperBound].plie) { continue }
            retires.formUnion(place)
            // « pour demain », « à 14h » : le petit mot part avec la date.
            if place.lowerBound > 0, Self.liaisons.contains(mots[place.lowerBound - 1].plie) { retires.insert(place.lowerBound - 1) }
        }
        titre = mots.indices.filter { !retires.contains($0) }.map { mots[$0].brut }.joined(separator: " ")
            .trimmingCharacters(in: CharacterSet(charactersIn: " ,;:-–—"))
        guard titre.contains(where: \.isLetter) else { return nil }
    }

    // MARK: Les mots

    private struct Mot {
        let brut: String
        /// Sans accent, ni majuscule, ni ponctuation autour.
        let plie: String

        init(_ brut: Substring) {
            self.brut = String(brut)
            plie = brut.lowercased().replacingOccurrences(of: "’", with: "'")
                .folding(options: .diacriticInsensitive, locale: nil)
                .trimmingCharacters(in: CharacterSet(charactersIn: ",;:.!?()«»\""))
        }

        /// « 5 », « 05 », « 1er ».
        var quantieme: Int? {
            let chiffres = plie == "1er" ? "1" : plie
            guard (1...2).contains(chiffres.count), let n = Int(chiffres), (1...31).contains(n) else { return nil }
            return n
        }
    }

    private struct Trouve<Valeur> {
        let valeur: Valeur
        let place: Range<Int>
    }

    /// De gauche à droite, sans chevauchement.
    private static func parcourir<V>(_ mots: [Mot], _ lire: (Int) -> (V, Int)?) -> [Trouve<V>] {
        var trouves: [Trouve<V>] = []
        var i = 0
        while i < mots.count {
            if let (valeur, longueur) = lire(i) {
                trouves.append(Trouve(valeur: valeur, place: i..<(i + longueur)))
                i += longueur
            } else {
                i += 1
            }
        }
        return trouves
    }

    private static let liaisons: Set<String> = ["pour", "avant", "d'ici", "a", "vers", "des"]
    private static let moments: Set<String> = ["matin", "midi", "soir", "apres-midi"]
    private static let semaine = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"]
    private static let mois = [
        "janvier", "fevrier", "mars", "avril", "mai", "juin",
        "juillet", "aout", "septembre", "octobre", "novembre", "decembre",
    ]

    // MARK: Le jour

    /// Le jour écrit à partir du mot `i`, et le nombre de mots pris.
    private static func jour(_ mots: [Mot], _ i: Int, _ aujourdhui: Jour) -> (Jour, Int)? {
        switch mots[i].plie {
        case "aujourd'hui", "aujourdhui": return (aujourdhui, 1)
        case "demain": return (aujourdhui.ajouter(jours: 1), 1)
        case "apres-demain", "apresdemain": return (aujourdhui.ajouter(jours: 2), 1)
        case "apres" where i + 1 < mots.count && mots[i + 1].plie == "demain": return (aujourdhui.ajouter(jours: 2), 2)
        default: break
        }
        // « le lundi 5 janvier » : l'article ne compte que s'il annonce une date.
        let article = mots[i].plie == "le" ? 1 : 0
        var j = i + article
        guard j < mots.count else { return nil }
        let nomme = semaine.firstIndex(of: mots[j].plie).map { $0 + 1 }
        if nomme != nil { j += 1 }

        if let (jour, longueur) = date(mots, j, aujourdhui, annonce: article == 1 || nomme != nil) {
            // « lundi 6 » quand le 6 est un mardi : l'un des deux est faux, on ne propose pas l'autre.
            guard nomme == nil || nomme == jour.jourDeSemaine else { return nil }
            return (jour, j + longueur - i)
        }
        // « chaque lundi » se répète : ce n'est pas une date.
        guard let nomme, i == 0 || mots[i - 1].plie != "chaque" else { return nil }
        let suite = j < mots.count ? mots[j].plie : ""
        if suite == "dernier" || suite == "passe" { return nil }
        let ecart = (nomme - aujourdhui.jourDeSemaine + 7) % 7
        return (aujourdhui.ajouter(jours: ecart == 0 ? 7 : ecart), j - i + (suite == "prochain" ? 1 : 0))
    }

    /// « 5 janvier 2027 », « 5 janvier », « 14/11 », « 14/11/2026 », « 2026-11-14 » ; « 5 » seul s'il est `annonce`.
    private static func date(_ mots: [Mot], _ i: Int, _ aujourdhui: Jour, annonce: Bool) -> (Jour, Int)? {
        guard i < mots.count else { return nil }
        let mot = mots[i].plie
        if let jour = Jour(mot) { return (jour, 1) }
        if mot.contains("/") {
            let morceaux = mot.split(separator: "/", omittingEmptySubsequences: false)
            let nombres = morceaux.compactMap { Int($0) }
            guard nombres.count == morceaux.count, (2...3).contains(nombres.count) else { return nil }
            // « exercice 1/2 » est une fraction ; « 01/02 » ou « le 1/2 », une date.
            guard annonce || nombres.count == 3 || morceaux.contains(where: { $0.count == 2 }) else { return nil }
            if nombres.count == 3 {
                let annee = nombres[2] < 100 ? 2000 + nombres[2] : nombres[2]
                return Jour(annee: annee, mois: nombres[1], jour: nombres[0]).map { ($0, 1) }
            }
            return prochain(nombres[0], mois: nombres[1], aujourdhui).map { ($0, 1) }
        }
        guard let quantieme = mots[i].quantieme else { return nil }
        if i + 1 < mots.count, let rang = mois.firstIndex(of: mots[i + 1].plie) {
            if i + 2 < mots.count, mots[i + 2].plie.count == 4, let annee = Int(mots[i + 2].plie) {
                return Jour(annee: annee, mois: rang + 1, jour: quantieme).map { ($0, 3) }
            }
            return prochain(quantieme, mois: rang + 1, aujourdhui).map { ($0, 2) }
        }
        // « le 5 », mais pas « le 5 contre 5 » : rien ne suit, ou une heure.
        guard annonce, i + 1 == mots.count || heure(mots, i + 1) != nil || liaisons.contains(mots[i + 1].plie) else { return nil }
        return prochain(quantieme, aujourdhui).map { ($0, 1) }
    }

    /// Cette année, ou la suivante si le jour est passé. Le 29 février n'existe pas toujours : rien.
    private static func prochain(_ quantieme: Int, mois: Int, _ aujourdhui: Jour) -> Jour? {
        [aujourdhui.annee, aujourdhui.annee + 1].lazy
            .compactMap { Jour(annee: $0, mois: mois, jour: quantieme) }
            .first { $0 >= aujourdhui }
    }

    /// Ce mois-ci, ou le premier mois qui suit et qui a ce jour.
    private static func prochain(_ quantieme: Int, _ aujourdhui: Jour) -> Jour? {
        (0...12).lazy
            .compactMap { ecart -> Jour? in
                let rang = aujourdhui.mois - 1 + ecart
                return Jour(annee: aujourdhui.annee + rang / 12, mois: rang % 12 + 1, jour: quantieme)
            }
            .first { $0 >= aujourdhui }
    }

    // MARK: L'heure

    /// « 14h », « 14h30 », « 14:30 », « 14 h 30 », « à midi ».
    private static func heure(_ mots: [Mot], _ i: Int) -> (Heure, Int)? {
        let mot = mots[i].plie
        let avant = i > 0 ? mots[i - 1].plie : ""
        if mot == "midi" { return avant == "a" ? (Heure(heure: 12, minute: 0)!, 1) : nil }

        var chiffres = mot, longueur = 1
        if let h = Int(mot), (0...23).contains(h), i + 1 < mots.count, mots[i + 1].plie == "h" {
            chiffres = mot + "h"
            longueur = 2
            if i + 2 < mots.count, mots[i + 2].plie.count == 2, Int(mots[i + 2].plie) != nil {
                chiffres += mots[i + 2].plie
                longueur = 3
            }
        }
        let morceaux = chiffres.split(whereSeparator: { $0 == "h" || $0 == ":" })
        let marques = chiffres.filter { $0 == "h" || $0 == ":" }
        guard marques.count == 1, let premier = morceaux.first, (1...2).contains(premier.count), let h = Int(premier),
              chiffres.hasPrefix(premier) else { return nil }
        var minutes = 0
        if morceaux.count == 2 {
            guard morceaux[1].count == 2, let m = Int(morceaux[1]) else { return nil }
            minutes = m
        } else if marques == ":" {
            return nil
        }
        // « Réviser 2h », « pendant 10h » : une durée, pas une heure.
        if ["pendant", "durant", "en"].contains(avant) || (h < 7 && avant != "a") { return nil }
        return Heure(heure: h, minute: minutes).map { ($0, longueur) }
    }
}
