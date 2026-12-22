// Jours, heures et instants tels que l'API les rend : à l'heure de Paris.
// Aucune dépendance à Calendar ni à la base des fuseaux : même résultat sous Linux, macOS et iOS.

import Foundation

/// Un jour civil, `AAAA-MM-JJ`. Une échéance est un `Jour`, jamais une `Date`.
public struct Jour: Hashable, Comparable, Sendable, Codable, CustomStringConvertible {
    public let annee: Int
    public let mois: Int
    public let jour: Int

    public init?(annee: Int, mois: Int, jour: Int) {
        guard (1...12).contains(mois), jour >= 1, jour <= Jour.joursDansMois(annee, mois) else { return nil }
        self.annee = annee
        self.mois = mois
        self.jour = jour
    }

    /// `AAAA-MM-JJ`, rien d'autre.
    public init?(_ texte: String) {
        let morceaux = texte.split(separator: "-", omittingEmptySubsequences: false)
        guard morceaux.count == 3, morceaux[0].count == 4, morceaux[1].count == 2, morceaux[2].count == 2,
              let a = Int(chiffres: morceaux[0]), let m = Int(chiffres: morceaux[1]), let j = Int(chiffres: morceaux[2])
        else { return nil }
        self.init(annee: a, mois: m, jour: j)
    }

    /// Jours écoulés depuis le 1er janvier 1970 (algorithme « days_from_civil » de H. Hinnant).
    public var numero: Int {
        let y = mois <= 2 ? annee - 1 : annee
        let ere = (y >= 0 ? y : y - 399) / 400
        let yoe = y - ere * 400
        let doy = (153 * (mois + (mois > 2 ? -3 : 9)) + 2) / 5 + jour - 1
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy
        return ere * 146_097 + doe - 719_468
    }

    public init(numero: Int) {
        let z = numero + 719_468
        let ere = (z >= 0 ? z : z - 146_096) / 146_097
        let doe = z - ere * 146_097
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100)
        let mp = (5 * doy + 2) / 153
        let m = mp < 10 ? mp + 3 : mp - 9
        self.annee = yoe + ere * 400 + (m <= 2 ? 1 : 0)
        self.mois = m
        self.jour = doy - (153 * mp + 2) / 5 + 1
    }

    public func ajouter(jours n: Int) -> Jour { Jour(numero: numero + n) }

    /// Nombre de jours de `self` à `autre` : positif si `autre` est plus tard.
    public func jours(jusqua autre: Jour) -> Int { autre.numero - numero }

    /// 1 = lundi … 7 = dimanche.
    public var jourDeSemaine: Int { ((numero + 3) % 7 + 7) % 7 + 1 }

    public var lundi: Jour { ajouter(jours: 1 - jourDeSemaine) }

    /// Numéro de semaine ISO 8601 (celui du site : `iso_week().week()`).
    public var semaine: Int {
        let jeudi = ajouter(jours: 4 - jourDeSemaine)
        let premier = Jour(annee: jeudi.annee, mois: 1, jour: 1)!
        return (jeudi.numero - premier.numero) / 7 + 1
    }

    public var description: String { String(format: "%04d-%02d-%02d", annee, mois, jour) }

    public static func < (a: Jour, b: Jour) -> Bool { a.numero < b.numero }

    public init(from decodeur: any Decoder) throws {
        let texte = try decodeur.singleValueContainer().decode(String.self)
        guard let j = Jour(texte) else {
            throw DecodingError.dataCorrupted(.init(codingPath: decodeur.codingPath, debugDescription: "jour attendu au format AAAA-MM-JJ"))
        }
        self = j
    }

    public func encode(to encodeur: any Encoder) throws {
        var c = encodeur.singleValueContainer()
        try c.encode(description)
    }

    static func joursDansMois(_ annee: Int, _ mois: Int) -> Int {
        switch mois {
        case 2: return (annee % 4 == 0 && annee % 100 != 0) || annee % 400 == 0 ? 29 : 28
        case 4, 6, 9, 11: return 30
        default: return 31
        }
    }
}

/// Une heure du jour, `HH:MM`.
public struct Heure: Hashable, Comparable, Sendable, Codable, CustomStringConvertible {
    public let heure: Int
    public let minute: Int

    public init?(heure: Int, minute: Int) {
        guard (0...23).contains(heure), (0...59).contains(minute) else { return nil }
        self.heure = heure
        self.minute = minute
    }

    public init?(_ texte: String) {
        let morceaux = texte.split(separator: ":", omittingEmptySubsequences: false)
        guard morceaux.count == 2, morceaux[0].count == 2, morceaux[1].count == 2,
              let h = Int(chiffres: morceaux[0]), let m = Int(chiffres: morceaux[1])
        else { return nil }
        self.init(heure: h, minute: m)
    }

    /// Minutes depuis minuit.
    public var minutes: Int { heure * 60 + minute }

    public var description: String { String(format: "%02d:%02d", heure, minute) }

    public static func < (a: Heure, b: Heure) -> Bool { a.minutes < b.minutes }

    public init(from decodeur: any Decoder) throws {
        let texte = try decodeur.singleValueContainer().decode(String.self)
        guard let h = Heure(texte) else {
            throw DecodingError.dataCorrupted(.init(codingPath: decodeur.codingPath, debugDescription: "heure attendue au format HH:MM"))
        }
        self = h
    }

    public func encode(to encodeur: any Encoder) throws {
        var c = encodeur.singleValueContainer()
        try c.encode(description)
    }
}

/// Un instant, avec le décalage horaire que le serveur a écrit (`2026-12-22T08:00:00+01:00`).
/// Le jour et l'heure affichés sont ceux du texte : jamais recalculés avec le fuseau du téléphone.
public struct Horodatage: Hashable, Comparable, Sendable, Codable, CustomStringConvertible {
    /// Secondes depuis 1970, en UTC.
    public let instant: Int
    /// Secondes à ajouter à l'UTC pour lire l'heure locale (3600 ou 7200 à Paris).
    public let decalage: Int

    public init(instant: Int, decalage: Int) {
        self.instant = instant
        self.decalage = decalage
    }

    /// Un instant lu à l'heure de Paris.
    public init(date: Date) {
        let t = Int(date.timeIntervalSince1970.rounded(.down))
        self.init(instant: t, decalage: Paris.decalage(instant: t))
    }

    /// `AAAA-MM-JJTHH:MM:SS` suivi de `Z` ou de `±HH:MM` ; les fractions de seconde sont ignorées.
    public init?(_ texte: String) {
        let c = Array(texte.utf8)
        guard c.count >= 20, c[4] == 0x2D, c[7] == 0x2D, c[10] == 0x54, c[13] == 0x3A, c[16] == 0x3A,
              let jour = Jour(String(decoding: c[0..<10], as: UTF8.self)),
              let h = Int(chiffres: Substring(String(decoding: c[11..<13], as: UTF8.self))),
              let m = Int(chiffres: Substring(String(decoding: c[14..<16], as: UTF8.self))),
              let s = Int(chiffres: Substring(String(decoding: c[17..<19], as: UTF8.self))),
              h < 24, m < 60, s < 61
        else { return nil }
        var i = 19
        if c[i] == 0x2E { // fraction
            i += 1
            while i < c.count, c[i] >= 0x30, c[i] <= 0x39 { i += 1 }
        }
        guard i < c.count else { return nil }
        var deca = 0
        if c[i] == 0x5A, i == c.count - 1 { // Z
            deca = 0
        } else if (c[i] == 0x2B || c[i] == 0x2D), c.count - i == 6, c[i + 3] == 0x3A,
                  let dh = Int(chiffres: Substring(String(decoding: c[(i + 1)..<(i + 3)], as: UTF8.self))),
                  let dm = Int(chiffres: Substring(String(decoding: c[(i + 4)..<(i + 6)], as: UTF8.self))),
                  dh < 24, dm < 60 {
            deca = (dh * 3600 + dm * 60) * (c[i] == 0x2D ? -1 : 1)
        } else {
            return nil
        }
        self.init(instant: jour.numero * 86_400 + h * 3600 + m * 60 + s - deca, decalage: deca)
    }

    public var date: Date { Date(timeIntervalSince1970: TimeInterval(instant)) }

    private var local: Int { instant + decalage }
    private var secondesDuJour: Int { ((local % 86_400) + 86_400) % 86_400 }

    /// Le jour, à l'heure du décalage écrit.
    public var jour: Jour { Jour(numero: (local - secondesDuJour) / 86_400) }

    public var heure: Heure { Heure(heure: secondesDuJour / 3600, minute: secondesDuJour % 3600 / 60)! }

    /// Texte tel que le serveur l'écrit.
    public var description: String {
        let d = abs(decalage)
        let signe = decalage < 0 ? "-" : "+"
        return "\(jour)T\(heure):" + String(format: "%02d", secondesDuJour % 60)
            + signe + String(format: "%02d:%02d", d / 3600, d % 3600 / 60)
    }

    public static func < (a: Horodatage, b: Horodatage) -> Bool {
        a.instant != b.instant ? a.instant < b.instant : a.decalage < b.decalage
    }

    public init(from decodeur: any Decoder) throws {
        let texte = try decodeur.singleValueContainer().decode(String.self)
        guard let h = Horodatage(texte) else {
            throw DecodingError.dataCorrupted(.init(codingPath: decodeur.codingPath, debugDescription: "instant ISO 8601 attendu"))
        }
        self = h
    }

    public func encode(to encodeur: any Encoder) throws {
        var c = encodeur.singleValueContainer()
        try c.encode(description)
    }
}

extension Int {
    /// Seulement des chiffres ASCII (`Int("+1")` et `Int("-1")` passeraient sinon).
    init?(chiffres texte: Substring) {
        guard !texte.isEmpty, texte.utf8.allSatisfy({ $0 >= 0x30 && $0 <= 0x39 }) else { return nil }
        self.init(texte)
    }
}
