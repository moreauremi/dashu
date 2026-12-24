// Une note écrite dans l'app sans l'éditeur : un titre et un texte tapés tels quels, rendus en Markdown pour le serveur.

import Foundation

public enum TexteLibre {
    /// `TITLE_MAX_CHARS` (src/notes/mod.rs) : le serveur compte les points de code.
    public static let titreMax = 200

    /// Ce qui part au serveur ; `nil` s'il n'y a rien. Un titre trop long se coupe, et reste entier au début du texte.
    public static func note(titre: String, corps: String) -> (titre: String, md: String)? {
        let titre = titre.trimmingCharacters(in: .whitespacesAndNewlines)
        let md = markdown(corps)
        guard !titre.isEmpty || !md.isEmpty else { return nil }
        guard titre.unicodeScalars.count > titreMax else { return (titre, md) }
        let court = String(String.UnicodeScalarView(titre.unicodeScalars.prefix(titreMax - 1))) + "…"
        return (court, [markdown(titre), md].filter { !$0.isEmpty }.joined(separator: "\n\n"))
    }

    /// Un retour à la ligne se voit : en Markdown, il en faut deux, sauf entre deux lignes d'une liste ou dans du code.
    /// Un `<` reste un signe, pas le début d'une balise que la lecture cacherait.
    public static func markdown(_ texte: String) -> String {
        var sortie = ""
        var dansLeCode = false
        var avant: (vide: Bool, liste: Bool)?
        for brute in texte.replacingOccurrences(of: "\r\n", with: "\n").split(separator: "\n", omittingEmptySubsequences: false) {
            let cloture = brute.drop(while: \.isWhitespace).hasPrefix("```")
            let code = dansLeCode || cloture
            let liste = !code && estUneListe(brute)
            let vide = !dansLeCode && brute.allSatisfy(\.isWhitespace)
            if let avant {
                let colles = dansLeCode || avant.vide || vide || (avant.liste && liste)
                sortie += colles ? "\n" : "\n\n"
            }
            // Quatre espaces en tête feraient du code.
            sortie += code ? String(brute) : (liste ? String(brute) : String(brute.drop(while: \.isWhitespace))).replacingOccurrences(of: "<", with: "\\<")
            avant = (vide, liste)
            if cloture { dansLeCode.toggle() }
        }
        return sortie.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// « - lait », « 2. relire », décalées ou non.
    private static func estUneListe(_ ligne: Substring) -> Bool {
        let debut = ligne.drop(while: \.isWhitespace)
        let chiffres = debut.prefix(while: \.isNumber)
        let suite = debut.dropFirst(chiffres.count)
        guard let marque = suite.first, suite.dropFirst().first == " " else { return false }
        return chiffres.isEmpty ? "-*+".contains(marque) : chiffres.count <= 9 && ".)".contains(marque)
    }
}
