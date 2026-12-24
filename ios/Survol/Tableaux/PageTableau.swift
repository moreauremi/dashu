import Observation
import SurvolKit
import UIKit

/// Le tableau blanc lui-même, la page de Survol : elle dessine, partage et enregistre. Le chargement, la reprise et les
/// contrôles sont ceux de `PageWeb`. La zone web reste la même jusqu'à la fermeture : les traits pas encore enregistrés y
/// survivent à un nouveau chargement.
@Observable @MainActor
final class PageTableau: PageWeb {
    private(set) var etat = MessageTableau.Etat.enregistre
    /// On ne peut pas dessiner en ce moment.
    private(set) var fige = false
    /// Des traits que le serveur n'a peut-être pas. Survit à un nouveau chargement, comme eux.
    @ObservationIgnored private(set) var aPerdre = false
    private(set) var pairs: [MessagePont.Pair] = []
    /// Le texte des objets choisis ; vide sans objet, ou sans texte.
    private(set) var selection = ""
    /// Le titre, un lien touché, un mot à montrer : l'affaire de l'écran.
    @ObservationIgnored var recevoir: (MessageTableau) -> Void = { _ in }

    init(tableau: Int, client: ClientAPI, serveur: URL) {
        super.init(chemin: "/app/tableaux/\(tableau)", billet: "/tableaux/\(tableau)/editeur", client: client, serveur: serveur)
        // La page déplace et agrandit son dessin elle-même : elle ne défile ni ne grossit jamais en entier.
        let vue = web.scrollView
        vue.isScrollEnabled = false
        vue.bounces = false
        vue.pinchGestureRecognizer?.isEnabled = false
    }

    #if DEBUG
    override var pageEssai: String { PageTableauEssai.html }
    #endif

    override func recharger() async {
        oublier()
        await super.recharger()
    }

    override func fermer() {
        super.fermer()
        oublier()
    }

    private func oublier() {
        etat = .enregistre
        fige = false
        pairs = []
        selection = ""
    }

    func postit() { lancer("return survolTableau.postit()") }

    /// Ferme le clavier et enregistre, en 8 secondes au plus. Faux : tout n'est pas au serveur.
    func terminer() async -> Bool { await appeler("return await survolTableau.terminer()") }

    func enregistrerEnQuittant() { enregistrerEnQuittant("return await survolTableau.enregistrer()") }

    override func lire(_ corps: Any) {
        guard let message = MessageTableau(corps) else { return }
        switch message {
        case .pret(let version):
            guard version == 1 else { return abandonner(ErreurSurvol.illisible) }
            // WebKit a pu le rallumer en chargeant la page.
            web.scrollView.pinchGestureRecognizer?.isEnabled = false
            estPrete()
        case .etat(.partie, _):
            abandonner(ErreurSurvol.refus(code: 404, message: ""))
        case .etat(let nouveau, let fige):
            etat = nouveau
            self.fige = fige
            switch nouveau {
            case .enregistre: aPerdre = false
            case .enCours: aPerdre = true
            // Avant d'être prête, l'ouverture n'a pas abouti : il n'y a rien à perdre.
            case .horsLigne where phase == .prete: aPerdre = true
            default: break
            }
            if nouveau == .session { Task { await recharger() } }
        case .pairs(let liste): pairs = liste
        case .selection(let texte): selection = texte
        case .titre, .lien, .message: recevoir(message)
        }
    }
}

/// Ce que la page d'un tableau peut dire à l'app, et rien d'autre : elle montre les textes des camarades, donc tout ce qui n'a
/// pas la forme prévue s'ignore, comme dans `MessagePont`.
enum MessageTableau: Equatable, Sendable {
    enum Etat: String, Sendable {
        case enregistre, enCours = "en_cours", horsLigne = "hors_ligne", partie, complet, session, lectureSeule = "lecture_seule"
    }

    case pret(version: Int)
    case etat(Etat, fige: Bool)
    case titre(String)
    case pairs([MessagePont.Pair])
    case selection(String)
    case lien(URL)
    case message(String)

    init?(_ corps: Any) {
        guard let champs = corps as? [String: Any], let type = champs["type"] as? String else { return nil }
        switch type {
        case "pret":
            guard let version = champs["version"] as? Int else { return nil }
            self = .pret(version: version)
        case "etat":
            guard let etat = (champs["valeur"] as? String).flatMap(Etat.init), let fige = champs["fige"] as? Bool else { return nil }
            self = .etat(etat, fige: fige)
        case "titre":
            guard let titre = champs["titre"] as? String, titre.count <= 200 else { return nil }
            self = .titre(titre)
        case "pairs":
            guard case .pairs(let liste)? = MessagePont(corps) else { return nil }
            self = .pairs(liste)
        case "selection":
            guard let texte = champs["texte"] as? String else { return nil }
            self = .selection(String(texte.prefix(2000)))
        case "lien":
            guard let url = (champs["url"] as? String).flatMap({ URL(string: $0) }), ["http", "https"].contains(url.scheme?.lowercased() ?? "") else { return nil }
            self = .lien(url)
        case "message":
            guard let texte = champs["texte"] as? String, !texte.isEmpty else { return nil }
            self = .message(String(texte.prefix(300)))
        default:
            return nil
        }
    }
}
