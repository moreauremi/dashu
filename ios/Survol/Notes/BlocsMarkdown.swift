import Foundation
import SurvolKit
import SwiftUI

/// Une note découpée en blocs pour la lecture native. Le Markdown est lu par le système
/// (`AttributedString`) : aucun HTML n'est interprété, et seules les images du compte se chargent (exigence 12).
struct BlocNote: Identifiable, Equatable, Sendable {
    enum Genre: Equatable, Sendable {
        case texte
        case titre(Int)
        /// `niveau` : 1 pour une liste, 2 pour une liste dans une liste.
        case puce(niveau: Int)
        case numero(Int, niveau: Int)
        case tache(faite: Bool, niveau: Int)
        case citation
        case code
        case separateur
        /// Une ligne d'un tableau, cellule par cellule ; la première porte les noms des colonnes.
        case ligne([AttributedString], entete: Bool)
        /// Son texte de remplacement, et l'image si elle est un fichier du compte ; sinon, le texte seulement.
        case image(String, ImageDeNote? = nil)
    }

    let id: Int
    var genre: Genre
    var texte: AttributedString

    /// Au-delà, les cellules d'une ligne ne se lisent pas sur un téléphone, et un tableau piégé figerait l'ouverture.
    static let colonnesMax = 20

    static func lire(_ markdown: String) -> [BlocNote] {
        let options = AttributedString.MarkdownParsingOptions(
            allowsExtendedAttributes: false,
            interpretedSyntax: .full,
            failurePolicy: .returnPartiallyParsedIfPossible
        )
        guard let lu = try? AttributedString(markdown: markdown, options: options) else {
            return markdown.isEmpty ? [] : [BlocNote(id: 0, genre: .texte, texte: AttributedString(markdown))]
        }

        var blocs: [BlocNote] = []
        /// Les éléments de liste déjà commencés : leur second paragraphe n'a plus de puce.
        var elements: Set<Int> = []
        var ligne: Int?

        func ajouter(_ genre: Genre, _ texte: AttributedString = AttributedString()) {
            blocs.append(BlocNote(id: blocs.count, genre: genre, texte: texte))
        }

        // Un tour par bloc : deux paragraphes voisins n'ont pas la même intention.
        for (bloc, plage) in lu.runs[\.presentationIntent] {
            // Le HTML écrit dans la note n'est ni montré ni interprété, comme sur le site.
            var texte = AttributedString()
            for morceau in lu[plage].runs {
                let enLigne = morceau.inlinePresentationIntent ?? []
                if enLigne.contains(.inlineHTML) || enLigne.contains(.blockHTML) { continue }
                if let adresse = morceau.imageURL {
                    ajouter(.image(String(lu[morceau.range].characters), ImageDeNote(adresse.absoluteString)))
                    continue
                }
                var bout = AttributedString(lu[morceau.range])
                // Le système reconnaît aussi les adresses nues. Souligné : la couleur seule ne se voit pas de tous.
                if morceau.link != nil { bout.swiftUI.underlineStyle = .single }
                texte.append(bout)
            }
            texte.presentationIntent = nil

            let intentions = bloc?.components ?? []
            // Tableau : une ligne par bloc, les cellules s'y ajoutent.
            if let rang = intentions.first(where: { $0.kind.estUneLigne }) {
                if ligne != rang.identity {
                    ligne = rang.identity
                    ajouter(.ligne([], entete: rang.kind == .tableHeaderRow))
                }
                if let dernier = blocs.indices.last, case .ligne(let cellules, let entete) = blocs[dernier].genre,
                   cellules.count < colonnesMax {
                    blocs[dernier].genre = .ligne(cellules + [texte], entete: entete)
                }
                continue
            }

            let genre = Self.genre(intentions, &texte, &elements)
            if texte.characters.isEmpty, genre != .separateur { continue }
            ajouter(genre, texte)
        }
        return blocs
    }

    private static func genre(
        _ intentions: [PresentationIntent.IntentType], _ texte: inout AttributedString, _ elements: inout Set<Int>
    ) -> Genre {
        var numero: (rang: Int, identite: Int)?
        var ordonnee = false
        var niveau = 0
        var citation = false
        // Du bloc lui-même vers ses parents.
        for intention in intentions {
            switch intention.kind {
            case .header(let niveau): return .titre(niveau)
            case .codeBlock:
                while texte.characters.last == "\n" { texte.characters.removeLast() }
                return .code
            case .thematicBreak: return .separateur
            case .listItem(let rang): if numero == nil { numero = (rang, intention.identity) }
            case .orderedList:
                if niveau == 0 { ordonnee = true }
                niveau += 1
            case .unorderedList: niveau += 1
            case .blockQuote: citation = true
            default: break
            }
        }
        guard let numero else { return citation ? .citation : .texte }
        guard elements.insert(numero.identite).inserted else { return .texte }
        // Les cases à cocher ne sont pas lues par le système : « [x] » reste au début du texte.
        let debut = String(texte.characters.prefix(4)).lowercased()
        for (marque, faite) in [("[ ] ", false), ("[x] ", true)] where debut == marque {
            texte.characters.removeFirst(4)
            return .tache(faite: faite, niveau: niveau)
        }
        return ordonnee ? .numero(numero.rang, niveau: niveau) : .puce(niveau: niveau)
    }
}

private extension PresentationIntent.Kind {
    var estUneLigne: Bool {
        switch self {
        case .tableHeaderRow, .tableRow: true
        default: false
        }
    }
}
