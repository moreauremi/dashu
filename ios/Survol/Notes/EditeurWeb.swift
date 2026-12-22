import Observation
import SurvolKit
import UIKit
import WebKit

/// La zone web qui porte l'éditeur du site (ios/ARCHITECTURE.md § 3) : elle s'ouvre avec un billet à usage
/// unique, ne quitte jamais la page de sa note, et ne parle à l'app que par `MessagePont`.
///
/// Elle vit dans le modèle de la note, pas dans la vue : ouvrir un iPhone Duo ne la recrée pas.
@Observable @MainActor
final class EditeurWeb: NSObject {
    enum Phase: Equatable { case fermee, charge, prete }

    private(set) var phase = Phase.fermee
    private(set) var etat = MessagePont.Etat.enregistre
    /// Coupure longue : la page n'accepte plus de texte.
    private(set) var fige = false
    private(set) var actifs: Set<Format> = []
    private(set) var annulable = false
    private(set) var retablissable = false
    private(set) var pairs: [MessagePont.Pair] = []

    @ObservationIgnored let web: WKWebView
    /// Les messages qui portent du texte, et les fins de session : l'affaire du modèle de la note.
    @ObservationIgnored var recevoir: (MessagePont) -> Void = { _ in }
    @ObservationIgnored private var prise: NSKeyValueObservation?
    @ObservationIgnored private var relache: Task<Void, Never>?
    /// Le clavier est à l'écran.
    private var clavier: Bool { web.window.map { $0.keyboardLayoutGuide.layoutFrame.height > $0.safeAreaInsets.bottom + 50 } ?? false }
    @ObservationIgnored var ouvrirLien: (LienNote?) -> Void = { _ in }
    @ObservationIgnored var echouer: (any Error) -> Void = { _ in }
    /// Avant un nouveau chargement : le texte que la page a peut-être perdu.
    @ObservationIgnored var avantDeRecharger: () async -> Void = {}

    @ObservationIgnored private let note: Int
    @ObservationIgnored private let client: ClientAPI
    @ObservationIgnored private let serveur: URL
    @ObservationIgnored private var essais = 0
    @ObservationIgnored private var tacheDeFond = UIBackgroundTaskIdentifier.invalid

    init(note: Int, client: ClientAPI, serveur: URL) {
        self.note = note
        self.client = client
        self.serveur = serveur
        let reglages = WKWebViewConfiguration()
        // Neuf à chaque note : ni cookie, ni fichier de la précédente (exigence 9).
        reglages.websiteDataStore = .nonPersistent()
        reglages.dataDetectorTypes = []
        reglages.preferences.javaScriptCanOpenWindowsAutomatically = false
        web = WebSansBarre(frame: .zero, configuration: reglages)
        super.init()
        reglages.userContentController.add(Relais(self), name: "survol")
        web.navigationDelegate = self
        web.uiDelegate = self
        web.allowsLinkPreview = false
        web.allowsBackForwardNavigationGestures = false
        web.scrollView.contentInsetAdjustmentBehavior = .never
        web.isOpaque = false
        web.backgroundColor = .clear
        #if DEBUG
        web.isInspectable = true
        #endif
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

    // MARK: Ouvrir

    /// Demande un billet et charge la page. Sans effet si elle est déjà là.
    func ouvrir() async {
        guard phase == .fermee else { return }
        essais = 0
        await charger()
    }

    /// Un 401, une session finie ou la mort du processus web : un billet neuf, jamais `reload()`
    /// (il renverrait le billet déjà utilisé). Deux essais, puis retour à la lecture native.
    private func recharger() async {
        guard phase != .fermee else { return }
        essais += 1
        phase = .charge
        pairs = []
        await avantDeRecharger()
        guard essais <= 2 else { return abandonner(ErreurSurvol.horsLigne) }
        await charger()
    }

    private func charger() async {
        phase = .charge
        #if DEBUG
        if ModeEssai.actif { return ouvrirLEssai() }
        #endif
        do {
            let billet: BilletEditeur = try await client.ecrire(.post, "/notes/\(note)/editeur", Vide())
            guard let secret = billet.billet, let page = URL(string: billet.url, relativeTo: serveur)?.absoluteURL, estLaPage(page)
            else { throw ErreurSurvol.illisible }
            var demande = URLRequest(url: page, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 20)
            demande.setValue(secret, forHTTPHeaderField: "X-Survol-Billet")
            web.load(demande)
        } catch {
            abandonner(error)
        }
    }

    #if DEBUG
    /// Sans serveur : une page de même structure (`PageEssai`), à l'adresse de la vraie.
    private func ouvrirLEssai() {
        web.loadHTMLString(PageEssai.html, baseURL: serveur.appending(path: "app/notes/\(note)"))
    }
    #endif

    private func abandonner(_ erreur: any Error) {
        fermer()
        echouer(erreur)
    }

    func fermer() {
        phase = .fermee
        pairs = []
        prise = nil
        web.stopLoading()
    }

    private func estLaPage(_ adresse: URL?) -> Bool {
        guard let adresse else { return false }
        return adresse.memeOrigine(que: serveur) && adresse.path() == "/app/notes/\(note)"
    }

    // MARK: Commander

    func format(_ format: Format) { lancer("return survolEditeur.format(f)", ["f": format.rawValue]) }
    func annuler() { lancer("return survolEditeur.annuler()") }
    func retablir() { lancer("return survolEditeur.retablir()") }

    /// Passe en écriture. WebKit n'ouvre le clavier seul que dans certains cas : sinon, un toucher dans le texte l'ouvre.
    func ecrire() {
        tenirLaPlace()
        web.becomeFirstResponder()
        lancer("return survolEditeur.ecrire()")
    }

    /// Ferme le clavier et enregistre. Faux : tout n'est pas au serveur, le brouillon reste.
    func terminer() async -> Bool { await appeler("return await survolEditeur.terminer()") }

    /// L'app quitte l'écran : on demande au système le temps d'enregistrer.
    func enregistrerEnQuittant() {
        guard phase == .prete, tacheDeFond == .invalid else { return }
        tacheDeFond = UIApplication.shared.beginBackgroundTask(withName: "note") { [weak self] in self?.finDeFond() }
        Task {
            _ = await appeler("return await survolEditeur.enregistrer()")
            finDeFond()
        }
    }

    private func finDeFond() {
        guard tacheDeFond != .invalid else { return }
        UIApplication.shared.endBackgroundTask(tacheDeFond)
        tacheDeFond = .invalid
    }

    private func lancer(_ corps: String, _ arguments: [String: String] = [:]) {
        Task { _ = await appeler(corps, arguments) }
    }

    /// `corps` est toujours écrit ici ; une valeur passe par `arguments`, jamais dans le texte du script.
    private func appeler(_ corps: String, _ arguments: [String: String] = [:]) async -> Bool {
        guard phase == .prete else { return false }
        let rendu = try? await web.callAsyncJavaScript(corps, arguments: arguments, in: nil, contentWorld: .page)
        return rendu as? Bool ?? false
    }

    // MARK: Écouter

    fileprivate func recu(_ message: WKScriptMessage) {
        let origine = message.frameInfo.securityOrigin
        guard message.frameInfo.isMainFrame, estLaPage(web.url),
              origine.protocol == serveur.scheme, origine.host == serveur.host(), origine.port == serveur.port ?? 0,
              let message = MessagePont(message.body)
        else { return }

        switch message {
        case .pret(let version, _):
            guard version == 1 else { return abandonner(ErreurSurvol.illisible) }
            phase = .prete
        case .etat(let nouveau, let fige):
            etat = nouveau
            self.fige = fige
            if nouveau == .session { Task { await recharger() } }
        case .selection(let actifs, let annuler, let retablir):
            self.actifs = actifs
            annulable = annuler
            retablissable = retablir
        case .pairs(let liste):
            pairs = liste
        case .brouillon:
            // On tape : c'est le curseur qui mène.
            prise = nil
        case .confirme, .copie:
            break
        }
        recevoir(message)
    }
}

// MARK: Navigation : la page de la note, et rien d'autre

extension EditeurWeb: WKNavigationDelegate, WKUIDelegate {
    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
        if action.targetFrame?.isMainFrame == true, estLaPage(action.request.url) { return .allow }
        if action.navigationType == .linkActivated {
            ouvrir(action.request.url)
            return .cancel
        }
        // `window.open` : refusé ici, il n'arriverait jamais à `createWebViewWith`, qui ouvre le lien et aucune fenêtre.
        return action.targetFrame == nil ? .allow : .cancel
    }

    func webView(_ webView: WKWebView, decidePolicyFor reponse: WKNavigationResponse) async -> WKNavigationResponsePolicy {
        #if DEBUG
        if ModeEssai.actif { return .allow }
        #endif
        switch (reponse.response as? HTTPURLResponse)?.statusCode {
        case 200: return .allow
        case 401: Task { await recharger() }
        case 404: abandonner(ErreurSurvol.refus(code: 404, message: ""))
        case 403: abandonner(ErreurSurvol.refus(code: 403, message: ""))
        default: abandonner(ErreurSurvol.indisponible(""))
        }
        return .cancel
    }

    /// `window.open` de l'éditeur (la fiche d'un lien) : WebKit ne l'appelle qu'après un geste. Aucune fenêtre ne s'ouvre ici.
    func webView(
        _ webView: WKWebView,
        createWebViewWith configuration: WKWebViewConfiguration,
        for action: WKNavigationAction,
        windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        ouvrir(action.request.url)
        return nil
    }

    private func ouvrir(_ adresse: URL?) {
        ouvrirLien(adresse.flatMap { LienNote($0, serveur: serveur) })
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        Task { await recharger() }
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: any Error) {
        // 102 : la navigation que nous venons de refuser ci-dessus, déjà traitée. -999 : remplacée par une autre.
        let code = (error as NSError).code
        guard phase == .charge, code != 102, code != NSURLErrorCancelled else { return }
        abandonner(ErreurSurvol.horsLigne)
    }
}

/// `WKUserContentController` garde fortement celui qui l'écoute : ce relais casse la boucle.
private final class Relais: NSObject, WKScriptMessageHandler {
    private weak var editeur: EditeurWeb?

    init(_ editeur: EditeurWeb) { self.editeur = editeur }

    func userContentController(_ controleur: WKUserContentController, didReceive message: WKScriptMessage) {
        editeur?.recu(message)
    }
}

/// Sans la barre « précédent, suivant, OK » que WebKit pose au-dessus du clavier : la nôtre la remplace.
private final class WebSansBarre: WKWebView {
    override var inputAccessoryView: UIView? { nil }
}
