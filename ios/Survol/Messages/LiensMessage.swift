import Foundation
import SwiftUI

/// Dans un message, seule l'adresse d'une note ou d'un fichier de Survol devient un lien, sous son nom ; une autre reste du
/// texte, comme sur le site : un camarade ne peut pas déguiser une adresse. Le filtre est celui des notes (`LienNote`).
enum LiensMessage {
    private static var adresses: Regex<Substring> { #/https?://[^\s<>"']+/# }

    static func texte(_ texte: String, serveur: URL) -> AttributedString {
        // La plupart des messages n'ont pas de lien.
        guard texte.contains("http") else { return AttributedString(texte) }
        var rendu = AttributedString()
        var debut = texte.startIndex
        for trouve in texte.matches(of: adresses) {
            guard let lien = cible(String(trouve.output), serveur: serveur) else { continue }
            rendu += AttributedString(String(texte[debut..<trouve.range.lowerBound]))
            var nom = AttributedString(lien.nom)
            nom.link = lien.adresse
            nom.swiftUI.underlineStyle = .single
            rendu += nom
            debut = trouve.range.upperBound
        }
        rendu += AttributedString(String(texte[debut...]))
        return rendu
    }

    /// Le même texte sur une ligne (aperçu, citation). Le serveur le coupe à 140 signes : une adresse coupée devient « … ».
    static func apercu(_ texte: String, serveur: URL) -> String {
        guard texte.contains("http") else { return texte }
        return texte.replacing(adresses) { trouve -> String in
            if trouve.range.upperBound == texte.endIndex, texte.unicodeScalars.count >= 140 { return "…" }
            return cible(String(trouve.output), serveur: serveur)?.nom ?? String(trouve.output)
        }
    }

    private static func cible(_ texte: String, serveur: URL) -> (nom: String, adresse: URL)? {
        guard let adresse = URL(string: texte), let lien = LienNote(adresse, serveur: serveur) else { return nil }
        switch lien {
        case .note: return ("Note de Survol", adresse)
        case .web(let page) where page.memeOrigine(que: serveur) && page.path().wholeMatch(of: #/(/e/[a-z0-9-]+)?/files/[0-9]+/#) != nil:
            return ("Fichier de Survol", adresse)
        case .web, .courriel: return nil
        }
    }
}
