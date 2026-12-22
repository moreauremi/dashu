// Versions d'app comparées nombre par nombre : « 1.10 » vient après « 1.9 ».

import Foundation

public struct VersionApp: Comparable, Sendable, Hashable, CustomStringConvertible {
    public let nombres: [Int]

    /// `1`, `1.0`, `1.10.2`… : des nombres séparés par des points, rien d'autre.
    public init?(_ texte: String) {
        let morceaux = texte.split(separator: ".", omittingEmptySubsequences: false)
        let nombres = morceaux.compactMap { Int(chiffres: $0) }
        guard !morceaux.isEmpty, nombres.count == morceaux.count else { return nil }
        self.nombres = nombres
    }

    public var description: String { nombres.map(String.init).joined(separator: ".") }

    /// Les zéros de fin ne comptent pas : « 1.0 » égale « 1 ».
    public static func < (a: VersionApp, b: VersionApp) -> Bool {
        for i in 0..<max(a.nombres.count, b.nombres.count) {
            let x = i < a.nombres.count ? a.nombres[i] : 0
            let y = i < b.nombres.count ? b.nombres[i] : 0
            if x != y { return x < y }
        }
        return false
    }

    public static func == (a: VersionApp, b: VersionApp) -> Bool { !(a < b) && !(b < a) }

    public func hash(into h: inout Hasher) {
        var n = nombres
        while n.last == 0 { n.removeLast() }
        h.combine(n)
    }
}

extension Moi {
    /// Vrai si le serveur demande une version plus récente que `actuelle`. Une `version_min` illisible n'exige rien.
    public func exigeMiseAJour(depuis actuelle: VersionApp) -> Bool {
        VersionApp(version_min).map { actuelle < $0 } ?? false
    }
}
