// L'arborescence des dossiers d'un compte, d'après `GET /folders`. Les règles sont celles du serveur
// (`src/folders/mod.rs`) : cinq niveaux de dossiers au plus sous l'espace, un nom unique parmi ses voisins,
// un dossier ne se déplace ni dans lui-même ni dans un de ses descendants. L'app vérifie avant d'envoyer pour
// griser le geste ; le serveur reste maître.

import Foundation

public struct ArbreFichiers: Sendable {
    /// Cinq niveaux de dossiers sous l'espace (`folders::MAX_DEPTH`).
    public static let niveauxMax = 5
    /// Longueur maximale d'un nom de dossier (`folders::NAME_MAX_CHARS`).
    public static let nomMax = 60

    private let parId: [Int: Dossier]

    public init(dossiers: [Dossier]) {
        parId = Dictionary(dossiers.map { ($0.id, $0) }, uniquingKeysWith: { _, dernier in dernier })
    }

    public func dossier(_ id: Int) -> Dossier? { parId[id] }

    /// Les sous-dossiers d'un dossier (`parent`) ou les dossiers de la racine d'un espace (`parent` nul), par nom.
    public func enfants(de parent: Int?, espace: String) -> [Dossier] {
        parId.values
            .filter { $0.parent == parent && $0.space == espace }
            .sorted { Self.avant($0.name, $1.name, $0.id, $1.id) }
    }

    /// De la racine de l'espace jusqu'au dossier, celui-ci compris. Vide si le dossier est inconnu.
    public func chemin(jusqua id: Int) -> [Dossier] {
        var liste: [Dossier] = []
        var courant: Int? = id
        // Borne : un cycle dans des données abîmées ne bloque pas l'app.
        while let c = courant, let d = parId[c], liste.count <= Self.niveauxMax + 1 {
            liste.insert(d, at: 0)
            courant = d.parent
        }
        return liste
    }

    /// Niveau d'un dossier sous son espace : 1 pour la racine de l'espace, 0 pour l'espace lui-même (`nil`).
    public func niveau(de id: Int?) -> Int { id.map { chemin(jusqua: $0).count } ?? 0 }

    /// Tous les dossiers qu'il contient, à tous les niveaux.
    public func descendants(de id: Int) -> Set<Int> {
        var trouves = Set<Int>()
        var aVoir = [id]
        while let c = aVoir.popLast() {
            for d in parId.values where d.parent == c && trouves.insert(d.id).inserted { aVoir.append(d.id) }
        }
        return trouves
    }

    /// Nombre de niveaux qu'occupe un dossier avec ses descendants : 1 s'il n'a pas de sous-dossier.
    public func hauteur(de id: Int) -> Int { hauteur(de: id, profondeur: 0) }

    private func hauteur(de id: Int, profondeur: Int) -> Int {
        // Borne : un cycle dans des données abîmées ne fait pas tourner l'app sans fin.
        guard profondeur <= Self.niveauxMax + 1 else { return profondeur }
        return 1 + (parId.values.filter { $0.parent == id }.map { hauteur(de: $0.id, profondeur: profondeur + 1) }.max() ?? 0)
    }

    /// Peut-on créer un dossier dans `parent` (nul : la racine de l'espace) ?
    public func peutCreer(dans parent: Int?) -> Bool { niveau(de: parent) < Self.niveauxMax }

    /// Peut-on déplacer ce dossier sous `cible` (nul : la racine de son espace ou d'un autre) ?
    public func peutDeplacer(_ id: Int, vers cible: Int?) -> Bool {
        guard parId[id] != nil else { return false }
        if let cible {
            guard let c = parId[cible], c.id != id, !descendants(de: id).contains(cible) else { return false }
            return niveau(de: c.id) + hauteur(de: id) <= Self.niveauxMax
        }
        return hauteur(de: id) <= Self.niveauxMax
    }

    /// Les dossiers où un dossier ou un fichier peut aller, d'un espace, dans l'ordre de l'arbre (parents avant enfants),
    /// avec leur niveau pour l'indentation. `sauf` : un dossier qu'on déplace (ni lui ni ses descendants).
    public func destinations(espace: String, sauf: Int? = nil) -> [(dossier: Dossier, niveau: Int)] {
        let exclus = sauf.map { descendants(de: $0).union([$0]) } ?? []
        var sortie: [(Dossier, Int)] = []
        func parcourir(_ parent: Int?, _ niveau: Int) {
            for d in enfants(de: parent, espace: espace) where !exclus.contains(d.id) {
                sortie.append((d, niveau))
                if niveau < Self.niveauxMax { parcourir(d.id, niveau + 1) }
            }
        }
        parcourir(nil, 1)
        return sortie.map { (dossier: $0.0, niveau: $0.1) }
    }

    /// Nom de dossier comme le serveur le nettoie : espaces blancs et caractères de contrôle réduits à une espace,
    /// 60 caractères au plus. Nul si rien ne reste.
    public static func nomPropre(_ brut: String) -> String? {
        let mots = brut.map { c in c.unicodeScalars.contains { CharacterSet.controlCharacters.contains($0) } ? " " : String(c) }
            .joined()
            .split(whereSeparator: { $0.isWhitespace })
            .joined(separator: " ")
        let court = String(mots.prefix(nomMax)).trimmingCharacters(in: .whitespacesAndNewlines)
        return court.isEmpty ? nil : court
    }

    /// Le serveur compare les noms voisins sans tenir compte de la casse ni des accents ; l'app s'y tient pour avertir.
    public func nomPris(_ nom: String, parent: Int?, espace: String, sauf: Int? = nil) -> Bool {
        enfants(de: parent, espace: espace).contains { $0.id != sauf && Self.memeNom($0.name, nom) }
    }

    static func memeNom(_ a: String, _ b: String) -> Bool {
        a.compare(b, options: [.caseInsensitive, .diacriticInsensitive]) == .orderedSame
    }

    static func avant(_ a: String, _ b: String, _ ia: Int, _ ib: Int) -> Bool {
        let r = a.compare(b, options: [.caseInsensitive, .diacriticInsensitive, .numeric])
        return r == .orderedSame ? ia < ib : r == .orderedAscending
    }
}
