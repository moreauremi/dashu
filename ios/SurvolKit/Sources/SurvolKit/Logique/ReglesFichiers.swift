// Ce que le serveur exige d'un fichier, reprise côté app pour le dire avant l'envoi, quand c'est possible
// (`src/files/mod.rs`, `src/files/quota.rs`). Le serveur ne refuse aucun type de fichier : seulement la taille
// (maximum par fichier, plafond du compte). Rien ici ne remplace sa réponse : un 413 s'affiche avec son message.

import Foundation

public enum RefusEnvoi: Equatable, Sendable {
    /// Plus gros que la taille maximale d'un fichier.
    case tropGros(max: Int)
    /// Ne tient plus sous le plafond du compte.
    case espacePlein(restant: Int, plafond: Int)
}

public extension Stockage {
    /// Ce qui reste avant le plafond (jamais négatif).
    var restant: Int { max(0, cap - used) }

    /// Pour cent, arrondi vers le bas, comme le serveur (peut dépasser 100).
    var pourcentage: Int { cap <= 0 ? 100 : Int(Double(used) * 100 / Double(cap)) }

    /// À partir de 90 % (comme la jauge du site).
    var presquePlein: Bool { cap <= 0 || used * 10 >= cap * 9 }

    /// Un fichier de cette taille tient-il ? Le serveur retient en plus les envois déjà ouverts : un « non » ici est sûr,
    /// un « oui » ne l'est pas.
    func refus(pour taille: Int) -> RefusEnvoi? {
        if taille > max_upload { return .tropGros(max: max_upload) }
        if used + taille > cap { return .espacePlein(restant: restant, plafond: cap) }
        return nil
    }
}

/// Les noms, comme le serveur les nettoie (`clean_name`, `renamed`, `split_name`).
public enum NomsFichiers {
    /// Longueur maximale d'un nom de fichier, en caractères (`NAME_MAX_CHARS`).
    public static let nomMax = 200

    /// « cours.pdf » : (« cours », « .pdf »). Sans extension, ou nom qui commence par un point : l'extension est vide.
    public static func decouper(_ nom: String) -> (base: String, extension: String) {
        guard let point = nom.lastIndex(of: "."), point > nom.startIndex, nom.index(after: point) < nom.endIndex else { return (nom, "") }
        return (String(nom[..<point]), String(nom[point...]))
    }

    private static let separateurs = CharacterSet(charactersIn: "/\\")

    private static func sansControle(_ s: String) -> String {
        var sortie = String.UnicodeScalarView()
        sortie.append(contentsOf: s.unicodeScalars.filter { !CharacterSet.controlCharacters.contains($0) })
        return String(sortie)
    }

    /// Le nom d'un envoi : ce qui suit le dernier séparateur, sans caractère de contrôle, 200 caractères au plus ;
    /// « fichier » s'il ne reste rien.
    public static func nettoye(_ brut: String) -> String {
        let fin = brut.components(separatedBy: separateurs).last ?? ""
        let propre = String(sansControle(fin).prefix(nomMax)).trimmingCharacters(in: .whitespacesAndNewlines)
        return ["", ".", ".."].contains(propre) ? "fichier" : propre
    }

    /// Le nouveau nom d'un fichier renommé : la partie tapée, nettoyée, et l'extension d'origine, qui ne change jamais.
    /// Une extension retapée n'est pas doublée. Nul si rien ne reste de la partie tapée.
    public static func renomme(ancien: String, saisi: String) -> String? {
        let ext = decouper(ancien).extension
        var base = sansControle(saisi.components(separatedBy: separateurs).last ?? "")
        if !ext.isEmpty, base.lowercased().hasSuffix(ext.lowercased()) { base = String(base.dropLast(ext.count)) }
        base = base.trimmingCharacters(in: .whitespacesAndNewlines)
        while base.hasSuffix(".") { base.removeLast() }
        base = base.trimmingCharacters(in: .whitespacesAndNewlines)
        if base.isEmpty || base == "." || base == ".." { return nil }
        let place = max(0, nomMax - ext.count)
        let court = String(base.prefix(place)).trimmingCharacters(in: .whitespacesAndNewlines)
        return court.isEmpty ? nil : court + ext
    }

    /// Un nom sûr pour un fichier posé sur le téléphone : jamais de chemin, pas de point au début, borné.
    /// Le nom du serveur est une donnée : `../../x` ne sort pas du dossier.
    public static func nomLocal(_ nom: String) -> String {
        var propre = nettoye(nom)
        while propre.hasPrefix(".") { propre.removeFirst() }
        return propre.isEmpty ? "fichier" : String(propre.prefix(120))
    }
}

/// Comment classer les fichiers d'un dossier. Les dossiers passent toujours avant, par nom.
public enum TriFichiers: String, CaseIterable, Sendable {
    case nom, date, taille

    public func trier(_ fichiers: [Fichier]) -> [Fichier] {
        fichiers.sorted { a, b in
            switch self {
            case .nom: ArbreFichiers.avant(a.name, b.name, a.id, b.id)
            case .date: (a.updated_at.instant, a.id) > (b.updated_at.instant, b.id)
            case .taille: (a.size, a.id) > (b.size, b.id)
            }
        }
    }
}

/// La famille d'un fichier d'après son type MIME (celui que le serveur tire de l'extension), pour choisir une icône et
/// un libellé lu par VoiceOver. Les types sont ceux de `mime_for` (`src/files/mod.rs`).
public enum TypeFichier: Sendable, Equatable {
    case image, video, audio, archive, pdf, texte, tableur, presentation, document, code, autre

    public init(mime: String) {
        switch mime {
        case let m where m.hasPrefix("image/"): self = .image
        case let m where m.hasPrefix("video/"): self = .video
        case let m where m.hasPrefix("audio/"): self = .audio
        case "application/zip": self = .archive
        case "application/pdf": self = .pdf
        case "text/plain", "text/markdown": self = .texte
        case "application/json", "text/html", "text/csv": self = .code
        case let m where m.contains("spreadsheetml"): self = .tableur
        case let m where m.contains("presentationml"): self = .presentation
        case "application/msword", "application/vnd.oasis.opendocument.text",
             "application/vnd.openxmlformats-officedocument.wordprocessingml.document": self = .document
        default: self = .autre
        }
    }

    /// Le mot que VoiceOver lit avant le nom (« Image, plan.png »).
    public var libelle: String {
        switch self {
        case .image: "Image"
        case .video: "Vidéo"
        case .audio: "Son"
        case .archive: "Archive"
        case .pdf: "PDF"
        case .texte: "Texte"
        case .tableur: "Tableur"
        case .presentation: "Présentation"
        case .document: "Document"
        case .code: "Données"
        case .autre: "Fichier"
        }
    }
}
