import Foundation

/// Ce que la page de l'éditeur peut dire à l'app (`frontend/editor/pont.js`), et rien d'autre.
/// La page montre le texte d'un camarade : tout ce qui n'a pas exactement la forme prévue est ignoré.
enum MessagePont: Equatable, Sendable {
    enum Etat: String, Sendable {
        case enregistre, enCours = "en_cours", horsLigne = "hors_ligne", conflit, partie, complet, session
    }

    struct Pair: Equatable, Sendable {
        let nom: String
        let initiales: String
        let couleur: String
    }

    case pret(version: Int, schema: Int)
    case etat(Etat, fige: Bool)
    case selection(actifs: Set<Format>, annuler: Bool, retablir: Bool)
    case pairs([Pair])
    case brouillon(titre: String, md: String, revision: Int)
    /// Le serveur vient d'enregistrer exactement ce texte.
    case confirme(titre: String, md: String)
    case copie(titre: String, md: String)
    case photo(ActionPhoto)
    /// Agrandir une image de la note.
    case image(fichier: Int)
    /// Le menu « / » : ouvert avec ses choix, ou `nil` quand il se ferme.
    case menu(MenuBlocs?)

    enum ActionPhoto: Equatable, Sendable {
        /// « Image » dans le menu « / ».
        case choisir
        case reessayer(UUID)
        case retirer(UUID)
    }

    /// Le serveur borne un message du direct à 1 Mio, une note à 200 000 caractères.
    static let tailleMax = 1 << 20

    init?(_ corps: Any) {
        guard let corps = corps as? [String: Any], let type = corps["type"] as? String else { return nil }

        func texte(_ cle: String, max: Int) -> String? {
            guard let valeur = corps[cle] as? String, valeur.utf8.count <= max else { return nil }
            return valeur
        }

        switch type {
        case "pret":
            guard let version = corps["version"] as? Int, let schema = corps["schema"] as? Int else { return nil }
            self = .pret(version: version, schema: schema)
        case "etat":
            guard let etat = texte("valeur", max: 20).flatMap(Etat.init), let fige = corps["fige"] as? Bool else { return nil }
            self = .etat(etat, fige: fige)
        case "selection":
            guard let actifs = corps["actifs"] as? [String], actifs.count <= Format.allCases.count,
                  let annuler = corps["annuler"] as? Bool, let retablir = corps["retablir"] as? Bool
            else { return nil }
            self = .selection(actifs: Set(actifs.compactMap(Format.init)), annuler: annuler, retablir: retablir)
        case "pairs":
            guard let liste = corps["liste"] as? [[String: Any]], liste.count <= 20 else { return nil }
            self = .pairs(liste.compactMap { pair in
                guard let nom = pair["nom"] as? String, let initiales = pair["initiales"] as? String,
                      let couleur = pair["couleur"] as? String
                else { return nil }
                return Pair(nom: String(nom.prefix(80)), initiales: String(initiales.prefix(3)), couleur: String(couleur.prefix(20)))
            })
        case "brouillon":
            guard let titre = texte("titre", max: 2000), let md = texte("md", max: Self.tailleMax),
                  let revision = corps["revision"] as? Int
            else { return nil }
            self = .brouillon(titre: titre, md: md, revision: revision)
        case "confirme", "copie":
            guard let titre = texte("titre", max: 2000), let md = texte("md", max: Self.tailleMax) else { return nil }
            self = type == "copie" ? .copie(titre: titre, md: md) : .confirme(titre: titre, md: md)
        case "photo":
            let action = corps["action"] as? String
            if action == "choisir" {
                self = .photo(.choisir)
                return
            }
            guard let cle = texte("cle", max: 36).flatMap(UUID.init(uuidString:)) else { return nil }
            switch action {
            case "reessayer": self = .photo(.reessayer(cle))
            case "retirer": self = .photo(.retirer(cle))
            default: return nil
            }
        case "image":
            guard let fichier = corps["fichier"] as? Int, fichier > 0 else { return nil }
            self = .image(fichier: fichier)
        case "menu":
            // Un autre genre viendra peut-être un jour : cette version ne sait pas le dessiner.
            guard texte("genre", max: 20) == "blocs", let ouvert = corps["ouvert"] as? Bool else { return nil }
            guard ouvert else {
                self = .menu(nil)
                return
            }
            guard let requete = texte("requete", max: 400), let liste = corps["choix"] as? [[String: Any]], liste.count <= 40 else { return nil }
            var vus: Set<String> = []
            self = .menu(MenuBlocs(requete: requete, choix: liste.compactMap { choix in
                guard let id = choix["id"] as? String, (1...40).contains(id.utf8.count), let titre = choix["titre"] as? String, !titre.isEmpty,
                      vus.insert(id).inserted
                else { return nil }
                func court(_ cle: String) -> String { String((choix[cle] as? String ?? "").prefix(80)) }
                return MenuBlocs.Choix(id: id, titre: String(titre.prefix(80)), detail: court("detail"), icone: court("icone"), groupe: court("groupe"))
            }))
        default:
            return nil
        }
    }
}

/// Les commandes de la barre de format : les mots de `runFormat` (`frontend/editor/mobile.js`).
enum Format: String, CaseIterable, Identifiable, Sendable {
    case titre = "h1", gras = "strong", italique = "em", puces = "bullet", numeros = "ordered", taches = "task", code

    var id: String { rawValue }

    var nom: String {
        switch self {
        case .titre: "Titre"
        case .gras: "Gras"
        case .italique: "Italique"
        case .puces: "Liste à puces"
        case .numeros: "Liste numérotée"
        case .taches: "Liste de tâches"
        case .code: "Code"
        }
    }

    var symbole: String {
        switch self {
        case .titre: "textformat.size"
        case .gras: "bold"
        case .italique: "italic"
        case .puces: "list.bullet"
        case .numeros: "list.number"
        case .taches: "checklist"
        case .code: "chevron.left.forwardslash.chevron.right"
        }
    }
}
