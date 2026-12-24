import Foundation

extension Int {
    /// Une taille de fichier : « 1,8 Mo », « 0 octet » (et pas « Zéro ko »). Comptée comme sur le site, 1 Go = 1024 Mo : sinon une
    /// limite de 2 Go se lit « 2,15 Go ».
    var enOctets: String { Int64(self).formatted(.byteCount(style: .memory, spellsOutZero: false)) }
}
