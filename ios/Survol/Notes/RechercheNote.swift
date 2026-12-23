import SwiftUI
import UIKit

/// Un mot cherché dans une note qu'on lit : les blocs surlignés, leur nombre, et la place de celui qu'on montre.
/// Une copie pour l'écran : le texte de la note n'est jamais touché.
struct MotsTrouves {
    struct Demande {
        let mot: String
        var comparer: String.CompareOptions = [.caseInsensitive, .diacriticInsensitive]
        var debutDeMot = false
        var finDeMot = false
    }

    struct Place {
        let rang: Int
        /// Nul : le titre de la note.
        let bloc: Int?
        /// De 0 à 1, dans son bloc : un bloc peut être plus haut que l'écran.
        let hauteur: Double
        let extrait: String
    }

    private(set) var titre = AttributedString()
    private(set) var blocs: [BlocNote]
    private(set) var nombre = 0
    private(set) var visee: Place?
    private let demande: Demande
    private let montre: Int

    /// raccourci : tout se repeint sur le fil principal à chaque lettre et à chaque flèche ; à sortir du fil si une très longue note saccade.
    init(_ demande: Demande, titre: String, blocs: [BlocNote], montre: Int) {
        self.demande = demande
        self.montre = montre
        self.blocs = blocs
        self.titre = surligner(AttributedString(titre), bloc: nil)
        for rang in blocs.indices {
            let bloc = blocs[rang]
            if case .ligne(let cellules, let entete) = bloc.genre {
                self.blocs[rang].genre = .ligne(cellules.map { surligner($0, bloc: bloc.id) }, entete: entete)
            } else {
                self.blocs[rang].texte = surligner(bloc.texte, bloc: bloc.id)
            }
        }
    }

    private mutating func surligner(_ texte: AttributedString, bloc: Int?) -> AttributedString {
        let brut = String(texte.characters)
        var peint = AttributedString()
        // Les deux textes ont les mêmes caractères : on avance du même pas dans l'un et dans l'autre.
        var fait = (brut: brut.startIndex, texte: texte.startIndex)
        var reste = brut.startIndex..<brut.endIndex
        while let plage = brut.range(of: demande.mot, options: demande.comparer, range: reste), !plage.isEmpty {
            reste = plage.upperBound..<brut.endIndex
            if demande.debutDeMot, plage.lowerBound > brut.startIndex, brut[brut.index(before: plage.lowerBound)].estDansUnMot { continue }
            if demande.finDeMot, plage.upperBound < brut.endIndex, brut[plage.upperBound].estDansUnMot { continue }

            let debut = texte.characters.index(fait.texte, offsetBy: brut.distance(from: fait.brut, to: plage.lowerBound))
            let fin = texte.characters.index(debut, offsetBy: brut.distance(from: plage.lowerBound, to: plage.upperBound))
            var trouve = AttributedString(texte[debut..<fin])
            if nombre == montre {
                trouve.swiftUI.backgroundColor = .yellow
                trouve.swiftUI.foregroundColor = .black
                let avant = brut.distance(from: brut.startIndex, to: plage.lowerBound)
                visee = Place(rang: nombre, bloc: bloc, hauteur: Double(avant) / Double(brut.count), extrait: Self.extrait(brut, plage))
            } else {
                trouve.swiftUI.backgroundColor = .yellow.opacity(0.3)
            }
            nombre += 1
            peint.append(AttributedString(texte[fait.texte..<debut]))
            peint.append(trouve)
            fait = (plage.upperBound, fin)
        }
        peint.append(AttributedString(texte[fait.texte...]))
        return peint
    }

    /// Le mot et ce qui l'entoure, pour VoiceOver.
    private static func extrait(_ brut: String, _ plage: Range<String.Index>) -> String {
        let debut = brut.index(plage.lowerBound, offsetBy: -40, limitedBy: brut.startIndex) ?? brut.startIndex
        let fin = brut.index(plage.upperBound, offsetBy: 40, limitedBy: brut.endIndex) ?? brut.endIndex
        return String(brut[debut..<fin])
    }
}

private extension Character {
    var estDansUnMot: Bool { isLetter || isNumber }
}

/// « Rechercher dans la note » : la barre de recherche d'iOS, sur la lecture dessinée par l'app. Sans réseau, sans la page web.
@Observable @MainActor
final class RechercheNote: NSObject, UIFindInteractionDelegate {
    private(set) var trouves: MotsTrouves?
    /// Change quand il faut amener à l'écran le mot montré, même s'il n'y en a qu'un.
    private(set) var pas = 0

    @ObservationIgnored private var titre = ""
    @ObservationIgnored private var blocs: [BlocNote] = []
    @ObservationIgnored private var demande: MotsTrouves.Demande?
    @ObservationIgnored private lazy var barre = UIFindInteraction(sessionDelegate: self)
    /// Porte la barre. La même à chaque fois, comme la zone web : elle appartient au modèle.
    @ObservationIgnored private(set) lazy var ancre: UIView = {
        let vue = Ancre()
        vue.addInteraction(barre)
        return vue
    }()

    /// La note telle qu'elle s'affiche. Changée pendant la recherche : on cherche dans le nouveau texte.
    func lire(titre: String, blocs: [BlocNote]) {
        guard titre != self.titre || blocs != self.blocs else { return }
        self.titre = titre
        self.blocs = blocs
        if demande != nil { chercher(rang: trouves?.visee?.rang ?? 0) }
    }

    func ouvrir() { barre.presentFindNavigator(showingReplace: false) }

    func fermer() {
        barre.dismissFindNavigator()
        oublier()
    }

    func chercher(_ nouvelle: MotsTrouves.Demande) {
        guard !nouvelle.mot.isEmpty else { return oublier() }
        demande = nouvelle
        // Aucun n'est montré encore : la barre demande aussitôt le suivant, donc le premier.
        chercher(rang: -1)
    }

    /// La flèche suivante (1) ou précédente (-1) ; après le dernier, le premier.
    func avancer(_ sens: Int) {
        guard let trouves, trouves.nombre > 0 else { return }
        chercher(rang: ((trouves.visee?.rang ?? -1) + sens + trouves.nombre) % trouves.nombre)
        pas += 1
        if let extrait = self.trouves?.visee?.extrait { AccessibilityNotification.Announcement(extrait).post() }
    }

    private func chercher(rang: Int) {
        guard let demande else { return }
        var nouveaux = MotsTrouves(demande, titre: titre, blocs: blocs, montre: rang)
        // Le texte a raccourci : on repart du premier.
        if rang >= 0, nouveaux.visee == nil, nouveaux.nombre > 0 { nouveaux = MotsTrouves(demande, titre: titre, blocs: blocs, montre: 0) }
        trouves = nouveaux
        barre.updateResultCount()
    }

    private func oublier() {
        demande = nil
        if trouves != nil { trouves = nil }
    }

    // MARK: Ce que demande la barre

    func findInteraction(_ interaction: UIFindInteraction, sessionFor view: UIView) -> UIFindSession? { SessionDeRecherche(self) }
    func findInteraction(_ interaction: UIFindInteraction, didEnd session: UIFindSession) { oublier() }
}

/// Ce que la barre d'iOS lit et demande. Elle ne propose pas de remplacer : `supportsReplacement` est faux d'origine.
private final class SessionDeRecherche: UIFindSession {
    private weak var recherche: RechercheNote?

    init(_ recherche: RechercheNote) {
        self.recherche = recherche
        super.init()
        searchResultDisplayStyle = .currentAndTotal
    }

    override var resultCount: Int { recherche?.trouves?.nombre ?? 0 }
    override var highlightedResultIndex: Int { recherche?.trouves?.visee?.rang ?? NSNotFound }

    override func performSearch(query: String, options: UITextSearchOptions?) {
        recherche?.chercher(MotsTrouves.Demande(
            mot: query,
            // Les accents ne comptent jamais ; les majuscules, si on le demande dans le menu de la loupe.
            comparer: (options?.stringCompareOptions ?? .caseInsensitive).union(.diacriticInsensitive),
            debutDeMot: options.map { $0.wordMatchMethod != .contains } ?? false,
            finDeMot: options?.wordMatchMethod == .fullWord
        ))
    }

    override func highlightNextResult(in direction: UITextStorageDirection) { recherche?.avancer(direction == .backward ? -1 : 1) }
    override func invalidateFoundResults() { recherche?.chercher(MotsTrouves.Demande(mot: "")) }
}

/// Comme dans l'exemple d'Apple : une vue qui porte la barre peut prendre le clavier.
private final class Ancre: UIView {
    override var canBecomeFirstResponder: Bool { true }
}

struct AncreDeRecherche: UIViewRepresentable {
    let recherche: RechercheNote

    func makeUIView(context: Context) -> UIView { recherche.ancre }
    func updateUIView(_ vue: UIView, context: Context) {}
}
