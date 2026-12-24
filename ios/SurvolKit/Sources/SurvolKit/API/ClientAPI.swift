// Le client de l'API de l'app (`/api/app/v1`). Un seul acteur : lui seul renouvelle le jeton.
// Règle d'or : seul un refus du renouvellement (`invalid_grant`) déconnecte. Réseau absent, 429, 5xx
// (dont le 503 « app coupée côté serveur ») et trousseau illisible ne déconnectent jamais.
// Un seul renouvellement à la fois, dans une tâche que l'écran ne peut pas annuler.

import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

public actor ClientAPI {
    private let racine: URL
    private let transport: any Transport
    private let coffre: any Coffre
    private let cache: Cache
    private let maintenant: @Sendable () -> Date

    private var acces: String?
    private var accesExpire = Date.distantPast
    /// Dernier jeton de renouvellement reçu : plus sûr que le trousseau si celui-ci a refusé l'écriture.
    private var renouvellement: String?
    private var renouvellementEnCours: Task<String, Error>?
    /// Le changement de mot de passe en route : le serveur coupe nos jetons et en rend de neufs. Tant qu'il n'a pas
    /// répondu, personne ne renouvelle (le jeton présenté serait déjà mort : `invalid_grant`, donc déconnexion).
    private var changementEnCours: Task<Bool, Error>?
    /// Le dernier renouvellement resté sans réponse utile. Sa réponse a pu se perdre après que le serveur a changé le jeton,
    /// et le serveur n'accepte l'ancien qu'une fois de plus : on ne gaspille pas cette reprise dans le même tunnel.
    private var renouvellementManque: (erreur: ErreurSurvol, date: Date)?
    /// Le temps, après un échec, où aucune demande ne renvoie le jeton (un écran en fait plusieurs à la suite).
    static let pauseApresEchec: TimeInterval = 10
    private var dernierContactNote = Date.distantPast
    /// La dernière lecture est partie sans réseau : la copie s'annonce hors ligne d'emblée, et le bandeau ne clignote pas.
    private var injoignable = false
    /// Change à chaque fin de session. Un acteur laisse passer d'autres appels pendant un `await` : une réponse partie
    /// sous une autre génération n'écrit et n'efface plus rien (elle a pu croiser une déconnexion, ou un autre compte).
    private var generation = 0

    /// `base` : l'adresse du serveur, sans `/api/app/v1` (celle-ci s'ajoute ; `/app/jeton` est à la racine).
    public init(base: URL, transport: any Transport, coffre: any Coffre, cache: Cache,
                maintenant: @escaping @Sendable () -> Date = { Date() }) {
        self.racine = base
        self.transport = transport
        self.coffre = coffre
        self.cache = cache
        self.maintenant = maintenant
        // Une fois par lancement (le client est créé au démarrage) : les fichiers ouverts hier ne restent pas sur le téléphone.
        FichiersLocaux(cache: cache.dossier).purgerOuverts()
    }

    // MARK: Lire, écrire, supprimer

    /// Émet le cache s'il existe, puis la réponse du serveur. Sans réseau : le cache est ré-émis avec `horsLigne`,
    /// et sans cache le flux se termine par `ErreurSurvol.horsLigne`.
    public nonisolated func lire<T: Codable & Sendable>(_ chemin: String, _ query: [String: String]) -> AsyncThrowingStream<Lu<T>, Error> {
        AsyncThrowingStream { suite in
            let tache = Task {
                do {
                    try await self.diffuser(chemin, query, suite)
                    suite.finish()
                } catch {
                    suite.finish(throwing: error)
                }
            }
            suite.onTermination = { _ in tache.cancel() }
        }
    }

    public func ecrire<C: Encodable & Sendable, T: Decodable & Sendable>(_ methode: Methode, _ chemin: String, _ corps: C) async throws -> T {
        guard let octets = try? JSONEncoder().encode(corps) else { throw ErreurSurvol.illisible }
        let reponse = try await appeler(methode.rawValue, chemin, [:], octets)
        // Une réponse vide (204) se lit comme `{}` : `Vide` la reçoit.
        guard let valeur = try? JSONDecoder().decode(T.self, from: reponse.isEmpty ? Data("{}".utf8) : reponse) else {
            throw ErreurSurvol.illisible
        }
        return valeur
    }

    public func supprimer(_ chemin: String) async throws {
        _ = try await appeler("DELETE", chemin, [:], nil)
    }

    // MARK: Octets bruts (fichiers)

    /// Un corps brut (un morceau de fichier) : rend le code et le corps tels que le serveur les donne, sans en faire
    /// une erreur. Les envois de fichiers lisent `received` dans un 409.
    public func envoyerOctets(_ methode: Methode, _ chemin: String, _ query: [String: String], _ corps: Data,
                              type: String) async throws -> (code: Int, corps: Data) {
        let reponse = try await appelerBrut(methode.rawValue, chemin, query, corps, type, delai: 60)
        return (reponse.code, reponse.octets)
    }

    /// Des octets gardés dans le cache du compte (la photo) : ils partent avec lui à la déconnexion.
    public nonisolated func octetsGardes(_ chemin: String) -> Data? { cache.lire(cle: Self.cle(chemin, [:]))?.octets }

    /// Les octets que l'app vient d'envoyer remplacent la copie ; `nil` l'efface.
    public nonisolated func garder(_ octets: Data?, pour chemin: String) {
        let cle = Self.cle(chemin, [:])
        if let octets { try? cache.ecrire(octets, cle: cle, date: Date()) } else { cache.supprimer(cle: cle) }
    }

    /// Les mêmes, relus au serveur et gardés. 404 : il n'y en a plus, la copie s'efface.
    public func lireOctets(_ chemin: String) async throws -> Data? {
        let depart = generation
        let cle = Self.cle(chemin, [:])
        do {
            let octets = try await appeler("GET", chemin, [:], nil)
            guard depart == generation else { throw CancellationError() }
            try? cache.ecrire(octets, cle: cle, date: maintenant())
            return octets
        } catch ErreurSurvol.refus(code: 404, message: _) {
            cache.supprimer(cle: cle)
            return nil
        }
    }

    /// Une requête `GET` déjà munie du jeton, pour un téléchargement que l'app fait en flux vers un fichier (`URLSession.download`) :
    /// `Transport` rend tout en mémoire, un fichier de 2 Go n'y tient pas. `apresRefus` : le serveur vient de répondre 401,
    /// on renouvelle d'abord. L'app ne garde pas cette requête.
    public func requeteAuthentifiee(_ chemin: String, _ query: [String: String] = [:], apresRefus: Bool = false) async throws -> URLRequest {
        let jeton: String
        if apresRefus { jeton = try await renouveler(echoue: acces) } else { jeton = try await jetonValide() }
        var r = try preparer("GET", chemin, query, nil, "application/json", jeton, 60)
        r.setValue("*/*", forHTTPHeaderField: "Accept")
        return r
    }

    /// Le dossier du cache du compte : les fichiers ouverts et les envois y vivent, et partent avec lui à la déconnexion.
    public nonisolated var dossierDuCache: URL { cache.dossier }

    /// La copie de l'iPhone, tout de suite et sans réseau, pour qu'un écran s'ouvre déjà rempli. Lit le disque : une fois,
    /// à la création du modèle, puis `lire` prend la suite.
    public nonisolated func enCache<T: Codable & Sendable>(_ chemin: String, _ query: [String: String] = [:]) -> Lu<T>? {
        guard let (octets, date) = cache.lire(cle: Self.cle(chemin, query)),
              let valeur = try? JSONDecoder().decode(T.self, from: octets) else { return nil }
        return Lu(valeur: valeur, date: date, horsLigne: false)
    }

    // MARK: Connexion et déconnexion

    /// Échange le code reçu au retour de `ASWebAuthenticationSession` contre les jetons (`POST /app/jeton`).
    /// Un code ne s'essaie qu'une fois : un code rejoué retire l'autorisation qu'il a créée.
    public func connecter(code: String, verificateur: String) async throws {
        let depart = generation
        do {
            _ = try await recevoir(try await demanderJetons(["sorte": "code", "code": code, "verificateur": verificateur]), depart)
        } catch is RefusDeGrant {
            throw ErreurSurvol.refus(code: 400, message: "La connexion a expiré. Recommence.")
        }
    }

    /// Efface d'abord ici (jeton d'accès, trousseau, cache), même hors ligne ; révoque ensuite.
    /// Le jeton de renouvellement passe à l'entrée « à révoquer » : `revoquerEnAttente()` le retente jusqu'à une réponse.
    public func deconnecter() async {
        let jeton = renouvellement ?? ((try? coffre.lire(.renouvellement)) ?? nil)
        finirLaSession()
        if let jeton { try? coffre.mettreARevoquer(jeton) }
        try? coffre.ecrire(nil, .renouvellement)
        try? cache.effacer()
        await revoquerEnAttente()
    }

    /// Tout ce que l'acteur sait de la session s'oublie, et les réponses encore en route ne compteront plus.
    private func finirLaSession() {
        generation += 1
        renouvellementEnCours = nil
        changementEnCours = nil
        renouvellementManque = nil
        injoignable = false
        acces = nil
        renouvellement = nil
    }

    /// `POST /app/revoquer` pour chaque jeton gardé à l'entrée « à révoquer ». À appeler aussi au lancement et au retour
    /// du réseau. Un jeton n'en sort que sur un 200, la seule réponse qui dit « c'est fait » ; sinon on retentera.
    public func revoquerEnAttente() async {
        for jeton in coffre.aRevoquer where await revoquer(jeton) { try? coffre.oublierRevoque(jeton) }
    }

    private func revoquer(_ jeton: String) async -> Bool {
        guard let url = Self.url(racine, "/app/revoquer", [:]),
              let corps = try? JSONEncoder().encode(["jeton": jeton]) else { return false }
        var r = URLRequest(url: url)
        r.httpMethod = "POST"
        r.httpBody = corps
        r.timeoutInterval = 20
        r.setValue("application/json", forHTTPHeaderField: "Content-Type")
        guard let (_, rep) = try? await transport.envoyer(r) else { return false }
        return rep.statusCode == 200
    }

    // MARK: Le compte (§ 2.5)

    /// Une demande sur le compte, sans cache. Un refus garde son code, sa phrase et son attente (`RefusCompte`) ;
    /// un 403 (mot de passe faux) ne renouvelle rien et ne déconnecte pas.
    @discardableResult
    public func regler(_ methode: String, _ chemin: String, corps: Data? = nil, type: String = "application/json") async throws -> Data {
        let reponse = try await appelerBrut(methode, chemin, [:], corps, type)
        guard (200..<300).contains(reponse.code) else { throw RefusCompte(code: reponse.code, attente: reponse.attente, octets: reponse.octets) }
        return reponse.octets
    }

    /// `POST /compte/mot-de-passe` : tout est coupé, ce téléphone compris, et la réponse porte ses jetons neufs. Ils sont
    /// au trousseau avant toute autre demande ; celles qui reçoivent 401 entre-temps attendent ces jetons.
    public func changerMotDePasse(actuel: String, nouveau: String) async throws {
        guard let corps = try? JSONEncoder().encode(["actuel": actuel, "nouveau": nouveau]) else { throw ErreurSurvol.illisible }
        let depart = generation
        for _ in 0..<2 {
            let jeton = try await jetonPose()
            guard depart == generation else { throw CancellationError() }
            // Tâche à part : l'écran qui se ferme ne doit pas perdre les jetons que le serveur vient de donner.
            let tache = Task { try await self.poserMotDePasse(corps, jeton, depart) }
            changementEnCours = tache
            let resultat = await tache.result
            guard depart == generation else { throw CancellationError() }
            changementEnCours = nil
            if try resultat.get() { return }
            // 401 : rien n'a changé, le jeton d'accès était périmé. On renouvelle, et on recommence une fois.
            _ = try await renouveler(echoue: jeton)
        }
        throw ErreurSurvol.illisible
    }

    /// Un jeton d'accès valable, quand aucun renouvellement ni changement n'est en route.
    private func jetonPose() async throws -> String {
        while true {
            let jeton = try await jetonValide()
            if renouvellementEnCours == nil, changementEnCours == nil { return jeton }
            _ = await renouvellementEnCours?.result
            _ = await changementEnCours?.result
            // Laisse passer celui qui a lancé la tâche : c'est lui qui la range.
            await Task.yield()
        }
    }

    /// Faux sur un 401 : le serveur n'a rien changé.
    private func poserMotDePasse(_ corps: Data, _ jeton: String, _ depart: Int) async throws -> Bool {
        guard depart == generation else { throw CancellationError() }
        let (octets, rep) = try await envoyerBrut(try preparer("POST", "/compte/mot-de-passe", [:], corps, "application/json", jeton, 20))
        if rep.statusCode == 401 { return false }
        guard (200..<300).contains(rep.statusCode) else { throw RefusCompte(rep, octets) }
        guard let neufs = try? JSONDecoder().decode(Jetons.self, from: octets) else { throw ErreurSurvol.illisible }
        _ = try await recevoir(neufs, depart)
        return true
    }

    /// Supprimer un compte sans mot de passe, juste après une vraie reconnexion. Les jetons neufs ne servent qu'ici : si la
    /// personne s'est reconnectée avec un autre compte, rien ne part, ils se révoquent, et la session en place ne bouge pas.
    public func supprimerLeCompte(_ compte: Int, code: String, verificateur: String) async throws {
        let depart = generation
        let neufs: Jetons
        do {
            neufs = try await demanderJetons(["sorte": "code", "code": code, "verificateur": verificateur])
        } catch is RefusDeGrant {
            throw ErreurSurvol.refus(code: 400, message: "La connexion a expiré. Recommence.")
        } catch ErreurSurvol.horsLigne, ErreurSurvol.illisible {
            throw Self.rienSupprime
        }
        /// La demande de suppression est partie : avant, une coupure ne laisse aucun doute.
        var partie = false
        do {
            let moi = try await demanderAvec(neufs.acces, "GET", "/moi", nil)
            guard try JSONDecoder().decode(Titulaire.self, from: moi).id == compte else {
                throw RefusCompte(code: 409, message: "Tu t’es reconnecté avec un autre compte : rien n’a été supprimé.")
            }
            guard depart == generation else { throw CancellationError() }
            let corps = try JSONEncoder().encode(CorpsSuppression(compte: compte))
            partie = true
            _ = try await demanderAvec(neufs.acces, "POST", "/compte/suppression", corps)
        } catch {
            try? coffre.mettreARevoquer(neufs.renouvellement)
            await revoquerEnAttente()
            if !partie, (error as? RefusCompte)?.code != 409 { throw Self.rienSupprime }
            throw error
        }
    }

    private static let rienSupprime = RefusCompte(code: 0, message: "Rien n’a été supprimé : Survol n’a pas répondu. Réessaie.")

    private func demanderAvec(_ jeton: String, _ methode: String, _ chemin: String, _ corps: Data?) async throws -> Data {
        let (octets, rep) = try await envoyerBrut(try preparer(methode, chemin, [:], corps, "application/json", jeton, 20))
        guard (200..<300).contains(rep.statusCode) else { throw RefusCompte(rep, octets) }
        return octets
    }

    // MARK: Lecture avec cache

    private func diffuser<T: Codable & Sendable>(_ chemin: String, _ query: [String: String],
                                                 _ suite: AsyncThrowingStream<Lu<T>, Error>.Continuation) async throws {
        let cle = Self.cle(chemin, query)
        let depart = generation
        // raccourci : une recherche (`q`) change à chaque frappe, on ne la garde pas en fichier. Ni les anciennes pages d'une
        // conversation (`before`) : rien ne les relirait, et un message supprimé depuis y resterait.
        let gardee = query["q"] == nil && query["before"] == nil
        var copieRendue: Lu<T>?
        if gardee, let copie: Lu<T> = enCache(chemin, query) {
            let l = Lu(valeur: copie.valeur, date: copie.date, horsLigne: injoignable)
            copieRendue = l
            suite.yield(l)
        }
        do {
            let octets = try await appeler("GET", chemin, query, nil)
            guard depart == generation else { throw CancellationError() }
            guard let v = try? JSONDecoder().decode(T.self, from: octets) else { throw ErreurSurvol.illisible }
            // La même date, au bit près, que celle qu'on relira dans la copie : sinon la copie passerait pour plus récente.
            let date = Date(timeIntervalSince1970: maintenant().timeIntervalSince1970)
            if gardee { try? cache.ecrire(octets, cle: cle, date: date) }
            injoignable = false
            suite.yield(Lu(valeur: v, date: date, horsLigne: false))
        } catch let e as ErreurSurvol where e.serveurInjoignable {
            guard depart == generation else { throw CancellationError() }
            // Un service en panne (429, 5xx) ne dit rien des autres : seul le réseau absent vaut pour tous.
            if e == .horsLigne { injoignable = true }
            guard let c = copieRendue else { throw e }
            suite.yield(Lu(valeur: c.valeur, date: c.date, horsLigne: true))
        }
    }

    static func cle(_ chemin: String, _ query: [String: String]) -> String {
        query.isEmpty ? chemin : chemin + "?" + queryString(query)
    }

    // MARK: Appel authentifié

    private func appeler(_ methode: String, _ chemin: String, _ query: [String: String], _ corps: Data?) async throws -> Data {
        let reponse = try await appelerBrut(methode, chemin, query, corps, "application/json")
        guard (200..<300).contains(reponse.code) else { throw Self.erreur(reponse.code, reponse.octets) }
        return reponse.octets
    }

    /// Le code, le corps et `Retry-After`, sans interpréter les refus (sauf le 401, qui renouvelle le jeton une fois).
    private func appelerBrut(_ methode: String, _ chemin: String, _ query: [String: String], _ corps: Data?,
                             _ type: String, delai: TimeInterval = 20) async throws -> (code: Int, octets: Data, attente: Int?) {
        let depart = generation
        var jeton = try await jetonValide()
        for tentative in 0..<2 {
            // Jamais la demande d'un compte avec le jeton d'un autre.
            guard depart == generation else { throw CancellationError() }
            let octets: Data, rep: HTTPURLResponse
            do {
                (octets, rep) = try await envoyerBrut(try preparer(methode, chemin, query, corps, type, jeton, delai))
            } catch {
                // Une panne qui croise la déconnexion n'est pas une panne du compte suivant.
                guard depart == generation else { throw CancellationError() }
                throw error
            }
            guard depart == generation else { throw CancellationError() }
            if rep.statusCode == 401, tentative == 0 {
                jeton = try await renouveler(echoue: jeton)
                continue
            }
            if (200..<300).contains(rep.statusCode) { noterContact() }
            return (rep.statusCode, octets, rep.attente)
        }
        throw ErreurSurvol.illisible // inatteignable : la 2e tentative rend ou lève
    }

    /// Crée un élément que le serveur ne sait pas reconnaître s'il le reçoit deux fois. `ErreurSurvol` : il ne l'a pas créé,
    /// c'est sûr. `EnvoiIncertain` : il l'a peut-être ; à ne renvoyer que si la personne le demande.
    public func creer<C: Encodable & Sendable, T: Decodable & Sendable>(_ chemin: String, _ corps: C) async throws -> T {
        guard let octets = try? JSONEncoder().encode(corps) else { throw ErreurSurvol.illisible }
        let depart = generation
        var jeton = try await jetonValide()
        for tentative in 0..<2 {
            guard depart == generation else { throw CancellationError() }
            let requete = try preparer("POST", chemin, [:], octets, "application/json", jeton, 20)
            let recus: Data, rep: HTTPURLResponse
            do {
                (recus, rep) = try await transport.envoyer(requete)
            } catch let erreur as URLError where Self.jamaisPartie.contains(erreur.code) {
                throw ErreurSurvol.horsLigne
            } catch {
                throw EnvoiIncertain()
            }
            switch rep.statusCode {
            case 401 where tentative == 0:
                jeton = try await renouveler(echoue: jeton)
            case 200..<300:
                if depart == generation { noterContact() }
                guard let valeur = try? JSONDecoder().decode(T.self, from: recus) else { throw EnvoiIncertain() }
                return valeur
            // 503 : la porte de l'app est fermée, avant toute écriture. Les autres 5xx peuvent cacher une réponse perdue.
            case 500...502, 504...: throw EnvoiIncertain()
            default: throw Self.erreur(rep.statusCode, recus)
            }
        }
        throw ErreurSurvol.illisible // inatteignable : la 2e tentative rend ou lève
    }

    /// La connexion ne s'est pas ouverte : le serveur n'a rien reçu.
    private static let jamaisPartie: Set<URLError.Code> = [
        .notConnectedToInternet, .cannotFindHost, .dnsLookupFailed, .cannotConnectToHost,
    ]

    /// Seul endroit qui prépare une requête avec le jeton : c'est ici que les requêtes signées (J7) s'ajouteront.
    private func preparer(_ methode: String, _ chemin: String, _ query: [String: String], _ corps: Data?, _ type: String,
                          _ jeton: String, _ delai: TimeInterval) throws -> URLRequest {
        guard chemin.hasPrefix("/"), let url = Self.url(racine, "/api/app/v1" + chemin, query) else { throw ErreurSurvol.illisible }
        var r = URLRequest(url: url)
        r.httpMethod = methode
        r.timeoutInterval = delai
        r.cachePolicy = .reloadIgnoringLocalCacheData
        r.setValue("Bearer \(jeton)", forHTTPHeaderField: "Authorization")
        r.setValue("application/json", forHTTPHeaderField: "Accept")
        if let corps {
            r.httpBody = corps
            r.setValue(type, forHTTPHeaderField: "Content-Type")
        }
        return r
    }

    private func envoyerBrut(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        do {
            return try await transport.envoyer(r)
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            if Task.isCancelled { throw CancellationError() }
            throw ErreurSurvol.horsLigne
        }
    }

    private func noterContact() {
        let now = maintenant()
        guard now.timeIntervalSince(dernierContactNote) > 600 else { return }
        dernierContactNote = now
        cache.noterContact(now)
    }

    // MARK: Jetons

    /// Le réseau est revenu, ou l'app revient au premier plan : la prochaine demande peut renouveler le jeton. À attendre
    /// avant de recharger les écrans : une demande partie dans le tunnel finit d'abord, ils n'héritent pas de son échec.
    public func reseauRevenu() async {
        if let enCours = renouvellementEnCours { _ = await enCours.result }
        renouvellementManque = nil
    }

    private func jetonValide() async throws -> String {
        if let a = acces, accesExpire.timeIntervalSince(maintenant()) > 30 { return a }
        return try await renouveler(echoue: nil)
    }

    /// Un seul renouvellement à la fois : les autres appels attendent le même résultat. `echoue` est le jeton
    /// d'accès que le serveur vient de refuser : s'il a déjà été remplacé, on prend le nouveau sans rien redemander.
    private func renouveler(echoue: String?) async throws -> String {
        if let changement = changementEnCours {
            let depart = generation
            _ = await changement.result
            guard depart == generation else { throw CancellationError() }
        }
        if let enCours = renouvellementEnCours { return try await enCours.value }
        if let a = acces, a != echoue, accesExpire.timeIntervalSince(maintenant()) > 30 { return a }
        if let manque = renouvellementManque {
            let ecoule = maintenant().timeIntervalSince(manque.date)
            // Une horloge reculée ne prolonge pas la pause.
            if ecoule >= 0, ecoule < Self.pauseApresEchec { throw manque.erreur }
        }
        // Tâche à part : une annulation de l'appelant ne doit pas perdre le jeton que le serveur vient de changer.
        let depart = generation
        let tache = Task { try await self.renouvelerMaintenant(depart) }
        renouvellementEnCours = tache
        defer { if depart == generation { renouvellementEnCours = nil } }
        return try await tache.value
    }

    private func renouvelerMaintenant(_ depart: Int) async throws -> String {
        // La déconnexion a pu passer avant que cette tâche commence.
        guard depart == generation else { throw CancellationError() }
        let ancien: String
        if let r = renouvellement {
            ancien = r
        } else {
            // Un trousseau illisible (iPhone pas encore déverrouillé) n'est pas une déconnexion.
            let lu: String?
            do { lu = try coffre.lire(.renouvellement) } catch { throw ErreurSurvol.horsLigne }
            guard let r = lu else { throw ErreurSurvol.deconnecte }
            ancien = r
        }
        do {
            return try await recevoir(try await demanderJetons(["sorte": "renouvellement", "jeton": ancien]), depart)
        } catch let erreur as ErreurSurvol where erreur.serveurInjoignable {
            guard depart == generation else { throw CancellationError() }
            // Un 502 ou un 504 peut aussi cacher une réponse perdue.
            renouvellementManque = (erreur, maintenant())
            throw erreur
        } catch is RefusDeGrant {
            guard depart == generation else { throw CancellationError() }
            finirLaSession()
            try? coffre.ecrire(nil, .renouvellement)
            try? cache.effacer()
            throw ErreurSurvol.deconnecte
        }
    }

    private struct Jetons: Decodable { let acces: String; let renouvellement: String; let expire_dans: Int }
    private struct RefusDeGrant: Error {}

    /// Des jetons arrivés après la fin de leur session ne servent pas : ils se révoquent.
    private func recevoir(_ jetons: Jetons, _ depart: Int) async throws -> String {
        guard depart == generation else {
            try? coffre.mettreARevoquer(jetons.renouvellement)
            await revoquerEnAttente()
            throw CancellationError()
        }
        return appliquer(jetons)
    }

    @discardableResult
    private func appliquer(_ j: Jetons) -> String {
        acces = j.acces
        accesExpire = maintenant().addingTimeInterval(TimeInterval(j.expire_dans))
        renouvellementManque = nil
        renouvellement = j.renouvellement
        // Écrit au trousseau avant tout usage ; le serveur a déjà changé le jeton, donc une écriture ratée se retente une fois.
        if (try? coffre.ecrire(j.renouvellement, .renouvellement)) == nil { try? coffre.ecrire(j.renouvellement, .renouvellement) }
        return j.acces
    }

    /// `POST /app/jeton` (à la racine, sans jeton d'accès). 400 `invalid_grant` : `RefusDeGrant` ; tout le reste : erreur ordinaire.
    private func demanderJetons(_ corps: [String: String]) async throws -> Jetons {
        guard let url = Self.url(racine, "/app/jeton", [:]), let octets = try? JSONEncoder().encode(corps) else { throw ErreurSurvol.illisible }
        var r = URLRequest(url: url)
        r.httpMethod = "POST"
        r.httpBody = octets
        r.timeoutInterval = 20
        r.setValue("application/json", forHTTPHeaderField: "Content-Type")
        r.setValue("application/json", forHTTPHeaderField: "Accept")
        let (reponse, rep) = try await envoyerBrut(r)
        if (200..<300).contains(rep.statusCode) {
            guard let j = try? JSONDecoder().decode(Jetons.self, from: reponse) else { throw ErreurSurvol.illisible }
            return j
        }
        if rep.statusCode == 400, (try? JSONDecoder().decode(CorpsErreur.self, from: reponse))?.error == "invalid_grant" {
            throw RefusDeGrant()
        }
        throw Self.erreur(rep.statusCode, reponse)
    }

    // MARK: Erreurs et adresses

    struct CorpsErreur: Decodable { let error: String }

    static func erreur(_ code: Int, _ octets: Data) -> ErreurSurvol {
        let message = (try? JSONDecoder().decode(CorpsErreur.self, from: octets))?.error ?? "Erreur \(code)"
        switch code {
        case 409: return .conflit
        case 429, 500...: return .indisponible(message)
        // raccourci : le serveur ne distingue la lecture seule que par son message (`essai::MESSAGE`) ; un code dédié serait plus sûr.
        case 403 where message.contains("lecture seule"): return .lectureSeule(message)
        default: return .refus(code: code, message: message)
        }
    }

    static func url(_ base: URL, _ chemin: String, _ query: [String: String]) -> URL? {
        var s = base.absoluteString
        while s.hasSuffix("/") { s.removeLast() }
        s += chemin
        if !query.isEmpty { s += "?" + queryString(query) }
        return URL(string: s)
    }

    /// Clés triées, tout sauf les caractères non réservés encodé (un `+` ne devient pas une espace).
    static func queryString(_ query: [String: String]) -> String {
        func enc(_ s: String) -> String { s.addingPercentEncoding(withAllowedCharacters: nonReserves) ?? s }
        return query.sorted { $0.key < $1.key }.map { "\(enc($0.key))=\(enc($0.value))" }.joined(separator: "&")
    }

    private static let nonReserves = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")
}

extension ErreurSurvol {
    /// Réseau coupé, 429 ou 5xx : on retombe sur le cache, sans jamais déconnecter.
    public var serveurInjoignable: Bool {
        switch self {
        case .horsLigne, .indisponible: return true
        default: return false
        }
    }
}
