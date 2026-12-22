import Foundation

extension Int {
    /// Une taille de fichier : « 1,8 Mo », « 0 octet » (et pas « Zéro ko »).
    var enOctets: String { Int64(self).formatted(.byteCount(style: .file, spellsOutZero: false)) }
}
