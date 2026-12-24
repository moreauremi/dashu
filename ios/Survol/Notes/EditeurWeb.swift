import Observation
import SurvolKit
import UIKit
import WebKit

/// L'éditeur d'une note, la page du site : ses états, ses commandes, et la place du texte sous les barres et le clavier.
/// Le chargement, la reprise et les contrôles sont ceux de `PageWeb`.
@Observable @MainActor
final class EditeurWeb: PageWeb {
    private(set) var etat = MessagePont.Etat.enregistre
    /// Coupure longue : la page n'accepte plus de texte.
    private(set) var fige = false
    private(set) var actifs: Set<Format> = []
    private(set) var annulable = false
    private(set) var retablissable = false
    private(set) var pairs: [MessagePont.Pair] = []
    /// Le menu « / », quand la page l'ouvre.
    private(set) var menu: MenuBlocs?
    /// La page sait ouvrir le menu des blocs sur demande (le bouton « + » de la barre) ; un serveur d'avant non.
    private(set) var peutOuvrirLeMenu = false

    /// Les messages qui portent du texte, et les fins de session : l'affaire du modèle de la note.
    @ObservationIgnored var recevoir: (MessagePont) -> Void = { _ in }
    @ObservationIgnored private var prise: NSKeyValueObservation?
    @ObservationIgnored private var relache: Task<Void, Never>?
    @ObservationIgnored private var image: Task<Void, Never>?
    /// Le clavier est à l'écran.
    private var clavier: Bool { web.window.map { $0.keyboardLayoutGuide.layoutFrame.height > $0.safeAreaInsets.bottom + 50 } ?? false }

    init(note: Int, client: ClientAPI, serveur: URL) {
        super.init(chemin: "/app/notes/\(note)", billet: "/notes/\(note)/editeur", client: client, serveur: serveur)
        // Sans titre dans la barre, le système laisse le texte net derrière les boutons.
        web.scrollView.topEdgeEffect.style = .soft
        // Le clavier descend avec le doigt, en tirant la note vers le bas ; « OK » reste le geste sûr.
        web.scrollView.keyboardDismissMode = .interactive
    }

    #if DEBUG
    override var pageEssai: String { PageEssai.html }
    #endif

    override func recharger() async {
        pairs = []
        menu = nil
        peutOuvrirLeMenu = false
        await super.recharger()
    }

    override func fermer() {
        finirLaRecherche()
        super.fermer()
        pairs = []
        menu = nil
        peutOuvrirLeMenu = false
        prise = nil
    }

    /// La hauteur des barres du haut. La page est en `viewport-fit=cover` : WebKit lui laisse les marges, et la barre
    /// cachait le titre. On les rend à la zone de défilement : le texte commence dessous, puis passe derrière.
    func laisser(enHaut marge: CGFloat) {
        let vue = web.scrollView
        let avant = vue.contentInset.top
        guard abs(marge - avant) > 0.5 else { return }
        // En haut de la note, on y reste ; plus bas, la lecture ne bouge pas.
        let auDebut = vue.contentOffset.y <= 0.5 - avant
        vue.contentInset.top = marge
        vue.verticalScrollIndicatorInsets.top = marge
        // Pour WebKit aussi : amener le curseur à l'écran, c'est l'amener sous la barre.
        web.obscuredContentInsets.top = marge
        if auDebut { vue.contentOffset.y = -marge }
    }

    /// Pendant que le clavier monte, WebKit fait parfois défiler la page, et le titre repasse sous la barre. La note reste où
    /// elle était, jusqu'à ce que le clavier soit là, ou qu'on touche ou tape.
    private func tenirLaPlace() {
        let vue = web.scrollView
        let place = vue.contentOffset.y
        let auDebut = place <= 0.5 - vue.contentInset.top
        prise = vue.observe(\.contentOffset) { [weak self] vue, _ in
            // UIKit ne change le défilement que sur le fil principal.
            MainActor.assumeIsolated {
                guard !vue.isTracking, !vue.isDragging else { self?.prise = nil; return }
                let voulue = auDebut ? -vue.contentInset.top : place
                if abs(vue.contentOffset.y - voulue) > 0.5 { vue.setContentOffset(CGPoint(x: 0, y: voulue), animated: false) }
            }
        }
        relache?.cancel()
        relache = Task { [weak self] in
            // Le clavier d'abord, puis le temps que WebKit réagisse ; sans clavier (il est physique), deux secondes.
            for _ in 0..<20 where self?.clavier == false {
                try? await Task.sleep(for: .milliseconds(100))
                if Task.isCancelled { return }
            }
            try? await Task.sleep(for: .milliseconds(700))
            if !Task.isCancelled { self?.prise = nil }
        }
    }

    // MARK: Commander

    func format(_ format: Format) { lancer("return survolEditeur.format(f)", ["f": format.rawValue]) }
    func annuler() { lancer("return survolEditeur.annuler()") }
    func retablir() { lancer("return survolEditeur.retablir()") }

    /// La page efface « /mot », applique le bloc et referme le menu.
    func choisir(_ bloc: String) { lancer("return survolEditeur.choisir(id)", ["id": bloc]) }
    func fermerLeMenu() { lancer("return survolEditeur.fermerMenu()") }
    /// La page écrit « / » au curseur et ouvre le menu : le même qu'en tapant « / ».
    func ouvrirLeMenu() { lancer("return survolEditeur.ouvrirMenu()") }

    /// La page se dit prête avant que WebKit l'ait dessinée : montrée aussitôt, elle apparaît toute petite, puis grandit.
    /// La deuxième image demandée ne vient qu'une fois la première à l'écran. Une seconde au plus ; ensuite, sans attendre.
    func dessinee() async { await image?.value }

    /// Passe en écriture. WebKit n'ouvre le clavier seul que dans certains cas : sinon, un toucher dans le texte l'ouvre.
    func ecrire() {
        finirLaRecherche()
        tenirLaPlace()
        web.becomeFirstResponder()
        lancer("return survolEditeur.ecrire()")
    }

    /// La recherche d'iOS dans la page, qui se lit seulement : rien ne s'y remplace. Éteinte dès qu'on écrit.
    func chercher() {
        web.isFindInteractionEnabled = true
        web.findInteraction?.presentFindNavigator(showingReplace: false)
    }

    private func finirLaRecherche() {
        web.findInteraction?.dismissFindNavigator()
        web.isFindInteractionEnabled = false
    }

    /// Ferme le clavier et enregistre. Faux : tout n'est pas au serveur, le brouillon reste.
    func terminer() async -> Bool { await appeler("return await survolEditeur.terminer()") }

    func enregistrerEnQuittant() { enregistrerEnQuittant("return await survolEditeur.enregistrer()") }

    // MARK: Les photos (`frontend/editor/pont.js`)

    /// Faux sur un serveur qui ne sait pas encore les mettre dans une note.
    func photosNatives() async -> Bool { await appeler("return survolEditeur.photosNatives?.() ?? false") }

    /// Pose le repère « Envoi de… » au curseur, ou à la fin de la note.
    func photo(_ photo: PhotoEnRoute) async -> Bool {
        await appeler("return survolEditeur.photo(c, n)", ["c": photo.cle.uuidString, "n": photo.nom])
    }

    func photoEnvoyee(_ photo: PhotoEnRoute, fichier: Int) async -> Bool {
        await appeler("return survolEditeur.photoEnvoyee(c, Number(f), Number(l), Number(h))", [
            "c": photo.cle.uuidString, "f": String(fichier), "l": String(photo.place.largeur), "h": String(photo.place.hauteur),
        ])
    }

    func photoEchouee(_ photo: PhotoEnRoute) async -> Bool {
        await appeler("return survolEditeur.photoEchouee(c)", ["c": photo.cle.uuidString])
    }

    // MARK: Écouter

    override func lire(_ corps: Any) {
        guard let message = MessagePont(corps) else { return }
        switch message {
        case .pret(let version, _):
            guard version == 1 else { return abandonner(ErreurSurvol.illisible) }
            estPrete()
            image = Task { [weak self] in
                _ = await self?.appeler("""
                await Promise.race([
                  new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))),
                  new Promise((r) => setTimeout(r, 1000)),
                ])
                """)
            }
            // Un serveur d'avant ne connaît pas cette commande : sa page garde son menu.
            lancer("return survolEditeur.menusNatifs?.() ?? false")
            Task { peutOuvrirLeMenu = await appeler("return typeof survolEditeur.ouvrirMenu === 'function'") }
        case .etat(let nouveau, let fige):
            etat = nouveau
            self.fige = fige
            if fige { menu = nil }
            if nouveau == .session { Task { await recharger() } }
        case .selection(let actifs, let annuler, let retablir):
            self.actifs = actifs
            annulable = annuler
            retablissable = retablir
        case .pairs(let liste):
            pairs = liste
        case .menu(let nouveau):
            menu = nouveau
        case .brouillon:
            // On tape : c'est le curseur qui mène.
            prise = nil
        case .confirme, .copie, .photo, .image:
            break
        }
        recevoir(message)
    }
}
