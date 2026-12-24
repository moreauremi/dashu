import Observation
import SurvolKit
import UIKit
import WebKit

/// Une page de Survol dans une zone web de l'app : l'éditeur d'une note, un tableau blanc (ios/ARCHITECTURE.md § 3). Elle
/// s'ouvre avec un billet à usage unique, ne quitte jamais son adresse, et ne parle à l'app que par des messages vérifiés.
///
/// Elle vit dans un modèle, pas dans une vue : ouvrir un iPhone Duo ne la recrée pas.
@Observable @MainActor
class PageWeb: NSObject {
    enum Phase: Equatable { case fermee, charge, prete }

    private(set) var phase = Phase.fermee

    @ObservationIgnored let web: WKWebView
    @ObservationIgnored let serveur: URL
    @ObservationIgnored var ouvrirLien: (LienNote?) -> Void = { _ in }
    @ObservationIgnored var echouer: (any Error) -> Void = { _ in }
    /// Avant un nouveau chargement : ce que la page a peut-être perdu.
    @ObservationIgnored var avantDeRecharger: () async -> Void = {}

    /// Son adresse, la seule qu'elle affiche, et la route de l'API qui donne le billet.
    @ObservationIgnored private let chemin: String
    @ObservationIgnored private let routeDuBillet: String
    @ObservationIgnored private let client: ClientAPI
    @ObservationIgnored private var essais = 0
    @ObservationIgnored private var tacheDeFond = UIBackgroundTaskIdentifier.invalid

    init(chemin: String, billet: String, client: ClientAPI, serveur: URL) {
        self.chemin = chemin
        routeDuBillet = billet
        self.client = client
        self.serveur = serveur
        let reglages = WKWebViewConfiguration()
        // Neuf à chaque page : ni cookie, ni fichier de la précédente (exigence 9).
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

    // MARK: Ouvrir

    /// Demande un billet et charge la page. Sans effet si elle est déjà là.
    func ouvrir() async {
        guard phase == .fermee else { return }
        essais = 0
        await charger()
    }

    /// Un 401, une session finie ou la mort du processus web : un billet neuf, jamais `reload()`
    /// (il renverrait le billet déjà utilisé). Deux essais, puis on renonce.
    func recharger() async {
        guard phase != .fermee else { return }
        essais += 1
        phase = .charge
        await avantDeRecharger()
        // Fermée pendant l'attente : elle ne se rouvre pas.
        guard phase == .charge else { return }
        guard essais <= 2 else { return abandonner(ErreurSurvol.horsLigne) }
        await charger()
    }

    private func charger() async {
        phase = .charge
        #if DEBUG
        if ModeEssai.actif { return ouvrirLEssai() }
        #endif
        do {
            let billet: BilletEditeur = try await client.ecrire(.post, routeDuBillet, Vide())
            guard let secret = billet.billet, let page = URL(string: billet.url, relativeTo: serveur)?.absoluteURL, estLaPage(page)
            else { throw ErreurSurvol.illisible }
            var demande = URLRequest(url: page, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 20)
            demande.setValue(secret, forHTTPHeaderField: "X-Survol-Billet")
            guard phase == .charge else { return }
            web.load(demande)
        } catch {
            guard phase == .charge else { return }
            abandonner(error)
        }
    }

    #if DEBUG
    /// Sans serveur : une page de même structure, à l'adresse de la vraie.
    var pageEssai: String { "" }

    private func ouvrirLEssai() { web.loadHTMLString(pageEssai, baseURL: serveur.appending(path: String(chemin.dropFirst()))) }
    #endif

    func abandonner(_ erreur: any Error) {
        fermer()
        echouer(erreur)
    }

    func fermer() {
        phase = .fermee
        web.stopLoading()
    }

    private func estLaPage(_ adresse: URL?) -> Bool {
        guard let adresse else { return false }
        return adresse.memeOrigine(que: serveur) && adresse.path() == chemin
    }

    // MARK: Commander

    func lancer(_ corps: String, _ arguments: [String: String] = [:]) {
        Task { _ = await appeler(corps, arguments) }
    }

    /// `corps` est toujours écrit dans l'app ; une valeur passe par `arguments`, jamais dans le texte du script.
    func appeler(_ corps: String, _ arguments: [String: String] = [:]) async -> Bool {
        guard phase == .prete else { return false }
        let rendu = try? await web.callAsyncJavaScript(corps, arguments: arguments, in: nil, contentWorld: .page)
        return rendu as? Bool ?? false
    }

    /// L'app quitte l'écran : on demande au système le temps d'enregistrer.
    func enregistrerEnQuittant(_ corps: String) {
        guard phase == .prete, tacheDeFond == .invalid else { return }
        tacheDeFond = UIApplication.shared.beginBackgroundTask(withName: "page") { [weak self] in self?.finDeFond() }
        Task {
            _ = await appeler(corps)
            finDeFond()
        }
    }

    private func finDeFond() {
        guard tacheDeFond != .invalid else { return }
        UIApplication.shared.endBackgroundTask(tacheDeFond)
        tacheDeFond = .invalid
    }

    // MARK: Écouter

    /// Un message de la page, son origine déjà vérifiée. À chaque page de lire les siens, et d'ignorer le reste.
    func lire(_ corps: Any) {}

    /// La page a dit qu'elle est prête.
    func estPrete() { phase = .prete }

    fileprivate func recu(_ message: WKScriptMessage) {
        let origine = message.frameInfo.securityOrigin
        guard message.frameInfo.isMainFrame, estLaPage(web.url),
              origine.protocol == serveur.scheme, origine.host == serveur.host(), origine.port == serveur.port ?? 0
        else { return }
        lire(message.body)
    }
}

// MARK: Navigation : cette page, et rien d'autre

extension PageWeb: WKNavigationDelegate, WKUIDelegate {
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

    /// `window.open` de la page (la fiche d'un lien) : WebKit ne l'appelle qu'après un geste. Aucune fenêtre ne s'ouvre ici.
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
    private weak var page: PageWeb?

    init(_ page: PageWeb) { self.page = page }

    func userContentController(_ controleur: WKUserContentController, didReceive message: WKScriptMessage) {
        page?.recu(message)
    }
}

/// Sans la barre « précédent, suivant, OK » que WebKit pose au-dessus du clavier : la nôtre la remplace.
private final class WebSansBarre: WKWebView {
    override var inputAccessoryView: UIView? { nil }
}
