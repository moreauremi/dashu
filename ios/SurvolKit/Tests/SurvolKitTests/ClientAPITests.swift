import Foundation
import Testing
@testable import SurvolKit

@Suite struct ClientAPITests {
    let dossier = dossierTemporaire()
    var cache: Cache { Cache(dossier: dossier) }

    // MARK: Renouvellement

    @Test func vingtAppelsEn401NeDonnentQuUnRenouvellement() async throws {
        let serveur = FauxServeur()
        serveur.delaiMs = 15 // les appels se chevauchent vraiment
        let coffre = CoffreEspion(renouvellement: "R0", journal: serveur.journal)
        let api = client(serveur, coffre: coffre, cache: cache)
        // Un premier appel : un renouvellement (pas d'accès au départ), donc acces-1.
        _ = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(serveur.renouvellements == 1)
        // Le serveur oublie les accès : 20 appels reçoivent 401 à la fois.
        serveur.invaliderLesAcces()
        let reussis = await withTaskGroup(of: Bool.self) { groupe -> Int in
            for i in 0..<20 { groupe.addTask { (await lireTout(api.lire("/tasks", ["i": "\(i)"]) as AsyncThrowingStream<Lu<Echo>, Error>)).erreur == nil } }
            var n = 0
            for await ok in groupe where ok { n += 1 }
            return n
        }
        #expect(reussis == 20)
        #expect(serveur.renouvellements == 2, "un seul renouvellement pour les 20 appels en 401")
        #expect(coffre.valeur(.renouvellement) == "R2")
    }

    @Test func leNouveauJetonEstAuTrousseauAvantLePremierUsage() async throws {
        let serveur = FauxServeur()
        let coffre = CoffreEspion(renouvellement: "R0", journal: serveur.journal)
        let api = client(serveur, coffre: coffre, cache: cache)
        _ = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        let j = serveur.journal.tout
        let ecriture = try #require(j.firstIndex(of: "coffre renouvellement = R1"))
        let usage = try #require(j.firstIndex(of: "api acces-1 GET /api/app/v1/tasks"))
        #expect(ecriture < usage)
    }

    private func lecture(_ api: ClientAPI, _ chemin: String = "/tasks") async -> (valeurs: [Lu<Echo>], erreur: Error?) {
        await lireTout(api.lire(chemin, [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
    }

    /// Le serveur n'accepte l'ancien jeton qu'une fois de plus : elle ne se gaspille pas dans le tunnel.
    @Test func reponsePerduePuisReseauCoupeUneSeuleReprise() async throws {
        let serveur = FauxServeur()
        serveur.reponsesAPerdre = 1
        let coffre = CoffreEspion(renouvellement: "R0", journal: serveur.journal)
        let horloge = Horloge()
        try cache.ecrire(Data(#"{"n":9}"#.utf8), cle: "/tasks", date: Date())
        let api = client(serveur, coffre: coffre, cache: cache, horloge: horloge)
        // La réponse se perd. Les demandes suivantes du même écran montrent la copie, sans rien renvoyer.
        for _ in 0..<3 {
            let r = await lecture(api)
            #expect(r.erreur == nil)
            #expect(r.valeurs.last?.valeur == Echo(n: 9))
            #expect(r.valeurs.last?.horsLigne == true)
        }
        #expect(serveur.requetes == 1)
        // Toujours dans le tunnel, plus tard : un essai pour la demande suivante, qui n'arrive pas au serveur.
        serveur.coupe = true
        horloge.avancer(ClientAPI.pauseApresEchec + 1)
        #expect((await lecture(api)).valeurs.last?.horsLigne == true)
        #expect((await lecture(api, "/notes")).erreur as? ErreurSurvol == .horsLigne)
        #expect(serveur.requetes == 2)
        #expect(serveur.renouvellements == 1)
        #expect(coffre.valeur(.renouvellement) == "R0", "toujours connecté")
        // Le réseau revient : une seule reprise pour tous les écrans.
        serveur.coupe = false
        serveur.delaiMs = 15
        await api.reseauRevenu()
        async let a = lecture(api), b = lecture(api, "/notes"), c = lecture(api, "/spaces")
        for r in await [a, b, c] {
            #expect(r.erreur == nil)
            #expect(r.valeurs.last?.valeur == Echo(n: 1))
            #expect(r.valeurs.last?.horsLigne == false)
        }
        #expect(serveur.renouvellements == 2)
        #expect(coffre.valeur(.renouvellement) == "R2")
    }

    /// Sans signal de retour, la demande suivante réessaie quand même, une fois la pause passée.
    @Test func laPauseFinitSeule() async throws {
        let serveur = FauxServeur()
        serveur.reponsesAPerdre = 1
        let horloge = Horloge()
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0", journal: serveur.journal), cache: cache, horloge: horloge)
        #expect((await lecture(api)).erreur as? ErreurSurvol == .horsLigne)
        horloge.avancer(ClientAPI.pauseApresEchec)
        #expect((await lecture(api)).erreur == nil)
    }

    /// Le réseau revient pendant qu'une demande finit d'échouer : le retour l'attend, et la suivante repart.
    @Test func leRetourDuReseauAttendLaDemandeEnRoute() async throws {
        let serveur = FauxServeur()
        serveur.delaiMs = 100
        serveur.coupe = true
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0", journal: serveur.journal), cache: cache)
        let enRoute = Task { await lecture(api) }
        try await Task.sleep(nanoseconds: 30_000_000)
        await api.reseauRevenu()
        #expect(serveur.requetes == 1, "la demande en route est finie")
        serveur.coupe = false
        #expect((await enRoute.value).erreur as? ErreurSurvol == .horsLigne)
        #expect((await lecture(api)).erreur == nil)
    }

    @Test func unAppelAnnuleNeFaitPasPerdreLeJetonRenouvele() async throws {
        let serveur = FauxServeur()
        serveur.delaiMs = 80
        let coffre = CoffreEspion(renouvellement: "R0", journal: serveur.journal)
        let api = client(serveur, coffre: coffre, cache: cache)
        let tache = Task { try await api.ecrire(.post, "/tasks", Vide()) as Echo }
        try await Task.sleep(nanoseconds: 20_000_000)
        tache.cancel()
        _ = await tache.result
        try await Task.sleep(nanoseconds: 300_000_000)
        #expect(serveur.renouvellements == 1)
        #expect(coffre.valeur(.renouvellement) == "R1", "le serveur a changé le jeton : le trousseau doit avoir le nouveau")
    }

    @Test func accesExpireEstRenouveleAvantL_appel() async throws {
        let serveur = FauxServeur()
        serveur.expireDans = 60
        let horloge = Horloge()
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0", journal: serveur.journal), cache: cache, horloge: horloge)
        _ = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        horloge.avancer(45) // il reste 15 s : sous la marge de 30 s
        _ = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(serveur.renouvellements == 2)
    }

    // MARK: Seul invalid_grant déconnecte

    @Test func invalidGrantDeconnecteEtEfface() async throws {
        let serveur = FauxServeur(renouvellement: "autre")
        let coffre = CoffreEspion(renouvellement: "R0", journal: serveur.journal)
        try cache.ecrire(Data(#"{"n":9}"#.utf8), cle: "/tasks", date: Date())
        let api = client(serveur, coffre: coffre, cache: cache)
        let r = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(r.erreur as? ErreurSurvol == .deconnecte)
        #expect(coffre.valeur(.renouvellement) == nil)
        #expect(cache.lire(cle: "/tasks") == nil)
        // Ensuite, plus aucun appel au serveur : il n'y a plus de jeton.
        let avant = serveur.requetes
        let r2 = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(r2.erreur as? ErreurSurvol == .deconnecte)
        #expect(serveur.requetes == avant)
    }

    @Test(arguments: [429, 500, 502, 503]) func uneIndisponibiliteNeDeconnectePasAuRenouvellement(statut: Int) async throws {
        let serveur = FauxServeur()
        serveur.statutRenouvellement = statut
        let coffre = CoffreEspion(renouvellement: "R0", journal: serveur.journal)
        let api = client(serveur, coffre: coffre, cache: cache)
        let r = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(r.erreur as? ErreurSurvol == .indisponible("app coupée"))
        #expect(coffre.valeur(.renouvellement) == "R0", "le trousseau n'a pas bougé")
        // Quand le serveur revient, la connexion est intacte.
        serveur.statutRenouvellement = nil
        await api.reseauRevenu()
        let r2 = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(r2.erreur == nil)
    }

    @Test func reseauCoupeNeDeconnecteJamais() async throws {
        let serveur = FauxServeur()
        let coffre = CoffreEspion(renouvellement: "R0", journal: serveur.journal)
        let horloge = Horloge()
        let api = client(serveur, coffre: coffre, cache: cache, horloge: horloge)
        let bon = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(bon.valeurs.map(\.valeur) == [Echo(n: 1)])
        serveur.coupe = true
        horloge.avancer(7200) // l'accès a expiré : le renouvellement aussi tombe dans le vide
        // Avec cache : on rend la copie, hors ligne.
        let hors = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(hors.erreur == nil)
        #expect(hors.valeurs.last?.horsLigne == true)
        #expect(hors.valeurs.last?.valeur == Echo(n: 1))
        // Sans cache : horsLigne, jamais deconnecte.
        let sans = await lireTout(api.lire("/notes", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(sans.erreur as? ErreurSurvol == .horsLigne)
        #expect(coffre.valeur(.renouvellement) == "R1", "le trousseau est intact")
        // Une écriture hors ligne le dit aussi.
        await #expect(throws: ErreurSurvol.horsLigne) { let _: Echo = try await api.ecrire(.post, "/tasks", Vide()) }
        // Le réseau revient : tout repart, sans reconnexion.
        serveur.coupe = false
        await api.reseauRevenu()
        let revenu = await lireTout(api.lire("/notes", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(revenu.erreur == nil)
        #expect(revenu.valeurs.last?.horsLigne == false)
    }

    @Test func troussauIllisibleNeDeconnectePas() async throws {
        let serveur = FauxServeur()
        let coffre = CoffreEspion(renouvellement: "R0", journal: serveur.journal)
        coffre.rendreIllisible(true)
        let api = client(serveur, coffre: coffre, cache: cache)
        let r = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(r.erreur as? ErreurSurvol == .horsLigne)
        coffre.rendreIllisible(false)
        #expect((await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)).erreur == nil)
    }

    // MARK: Lecture avec cache

    @Test func leCacheEstEmisPuisLaReponseDuServeur() async throws {
        let serveur = FauxServeur()
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0"), cache: cache)
        let vieux = Date(timeIntervalSince1970: 1_700_000_000)
        try cache.ecrire(Data(#"{"n":42}"#.utf8), cle: "/tasks?status=all", date: vieux)
        let r = await lireTout(api.lire("/tasks", ["status": "all"]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(r.valeurs.map(\.valeur) == [Echo(n: 42), Echo(n: 1)])
        #expect(r.valeurs.first?.date == vieux)
        #expect(r.valeurs.last?.date == Date(timeIntervalSince1970: 1_800_000_000))
        // La réponse fraîche est gardée pour la prochaine fois.
        #expect(cache.lire(cle: "/tasks?status=all") != nil)
    }

    /// Un écran s'ouvre sur la copie, sans attendre ; et hors ligne, elle s'annonce hors ligne dès la deuxième lecture.
    @Test func laCopieSeLitToutDeSuiteEtNeClignotePas() async throws {
        let serveur = FauxServeur()
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0"), cache: cache)
        let rien: Lu<Echo>? = api.enCache("/tasks", ["status": "all"])
        #expect(rien == nil)
        func lecture() async -> [Bool] {
            await lireTout(api.lire("/tasks", ["status": "all"]) as AsyncThrowingStream<Lu<Echo>, Error>).valeurs.map(\.horsLigne)
        }
        #expect(await lecture() == [false])
        let copie: Lu<Echo>? = api.enCache("/tasks", ["status": "all"])
        #expect(copie?.valeur == Echo(n: 1))
        serveur.coupe = true
        #expect(await lecture() == [false, true])
        #expect(await lecture() == [true, true])
        serveur.coupe = false
        #expect(await lecture() == [true, false])
        #expect(await lecture() == [false, false])
    }

    /// Une route en panne n'annonce pas les autres hors ligne.
    @Test func unServiceEnPanneNeCoupePasLesAutres() async throws {
        let serveur = FauxServeur()
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0"), cache: cache)
        func lecture(_ chemin: String) async -> [Bool] {
            await lireTout(api.lire(chemin, [:]) as AsyncThrowingStream<Lu<Echo>, Error>).valeurs.map(\.horsLigne)
        }
        _ = await lecture("/tasks")
        _ = await lecture("/notes")
        serveur.statutApi = 503
        #expect(await lecture("/tasks") == [false, true])
        serveur.statutApi = nil
        #expect(await lecture("/notes") == [false, false])
    }

    @Test func uneRechercheNEstPasGardee() async throws {
        let serveur = FauxServeur()
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0"), cache: cache)
        _ = await lireTout(api.lire("/notes", ["q": "vlan"]) as AsyncThrowingStream<Lu<Echo>, Error>)
        let fichiers = (try? FileManager.default.contentsOfDirectory(atPath: dossier.path)) ?? []
        #expect(fichiers.allSatisfy { !$0.hasPrefix("_notes") }, "aucun fichier de recherche : \(fichiers)")
    }

    @Test func uneIndisponibiliteRendLeCache() async throws {
        let serveur = FauxServeur()
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0"), cache: cache)
        _ = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        serveur.statutApi = 503
        let r = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(r.erreur == nil)
        #expect(r.valeurs.last?.horsLigne == true)
    }

    // MARK: Erreurs du serveur

    @Test func lesErreursSontLesMessagesDuServeur() async throws {
        let serveur = FauxServeur()
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0"), cache: cache)
        serveur.statutApi = 403
        await #expect(throws: ErreurSurvol.lectureSeule("Ton essai est terminé : ton compte est en lecture seule. Tu peux exporter tes données.")) {
            let _: Echo = try await api.ecrire(.post, "/tasks", Vide())
        }
        serveur.statutApi = 409
        await #expect(throws: ErreurSurvol.conflit) { let _: Echo = try await api.ecrire(.patch, "/notes/1", Vide()) }
        serveur.statutApi = 404
        await #expect(throws: ErreurSurvol.refus(code: 404, message: "Ton essai est terminé : ton compte est en lecture seule. Tu peux exporter tes données.")) {
            try await api.supprimer("/tasks/9")
        }
    }

    @Test func uneReponseIllisibleEstIllisible() async throws {
        let serveur = FauxServeur()
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0"), cache: cache)
        let r = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<[Tache]>, Error>) // {"n":1} n'est pas une liste de tâches
        #expect(r.erreur as? ErreurSurvol == .illisible)
    }

    // MARK: Connexion et déconnexion

    @Test func connecterEchangeLeCodeEtGardeLeRenouvellement() async throws {
        let serveur = FauxServeur()
        let coffre = CoffreEspion(renouvellement: nil, journal: serveur.journal)
        let api = client(serveur, coffre: coffre, cache: cache)
        try await api.connecter(code: "bon-code", verificateur: "v")
        #expect(coffre.valeur(.renouvellement) == "R1")
        #expect((await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)).erreur == nil)
        #expect(serveur.renouvellements == 1, "l'accès du code sert : pas de renouvellement de plus")
        await #expect(throws: ErreurSurvol.refus(code: 400, message: "La connexion a expiré. Recommence.")) {
            try await api.connecter(code: "mauvais", verificateur: "v")
        }
    }

    @Test func deconnecterEffaceIciPuisRevoque() async throws {
        let serveur = FauxServeur()
        let coffre = CoffreEspion(renouvellement: "R0", journal: serveur.journal)
        let api = client(serveur, coffre: coffre, cache: cache)
        _ = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        #expect(cache.lire(cle: "/tasks") != nil)
        await api.deconnecter()
        #expect(coffre.valeur(.renouvellement) == nil)
        #expect(cache.lire(cle: "/tasks") == nil)
        #expect(serveur.revocations == ["R1"])
        #expect(coffre.valeur(.aRevoquer) == nil, "révoqué : l'entrée est vidée")
        // Plus aucun jeton : l'app est déconnectée.
        #expect((await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)).erreur as? ErreurSurvol == .deconnecte)
    }

    @Test func deconnecterSansReseauGardeLaRevocationPourPlusTard() async throws {
        let serveur = FauxServeur()
        let coffre = CoffreEspion(renouvellement: "R0", journal: serveur.journal)
        let api = client(serveur, coffre: coffre, cache: cache)
        _ = await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)
        serveur.coupe = true
        await api.deconnecter()
        #expect(coffre.valeur(.renouvellement) == nil, "tout est effacé ici, même sans réseau")
        #expect(cache.lire(cle: "/tasks") == nil)
        #expect(coffre.valeur(.aRevoquer) == "R1", "le jeton attend d'être révoqué")
        // 503 : la révocation reste en attente.
        serveur.coupe = false
        serveur.statutRevocation = 503
        await api.revoquerEnAttente()
        #expect(coffre.valeur(.aRevoquer) == "R1")
        // Le serveur répond : c'est fait.
        serveur.statutRevocation = 200
        await api.revoquerEnAttente()
        #expect(coffre.valeur(.aRevoquer) == nil)
        #expect(serveur.revocations == ["R1", "R1"])
    }

    // MARK: Une réponse qui croise la déconnexion

    @Test func unRenouvellementEnRouteNeRecreePasLaSession() async throws {
        let serveur = FauxServeur()
        serveur.retenir("/app/jeton")
        let coffre = CoffreEspion(renouvellement: "R0", journal: serveur.journal)
        let api = client(serveur, coffre: coffre, cache: cache)
        let lecture = Task { await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>) }
        try await serveur.attendre("/app/jeton")
        await api.deconnecter()
        serveur.liberer("/app/jeton")
        let r = await lecture.value
        #expect(r.erreur is CancellationError, "ni une donnée, ni « tu es déconnecté » : \(String(describing: r.erreur))")
        #expect(coffre.valeur(.renouvellement) == nil)
        #expect(serveur.revocations == ["R0", "R1"], "le jeton arrivé trop tard est révoqué aussi")
        #expect(coffre.valeur(.aRevoquer) == nil)
        #expect(cache.lire(cle: "/tasks") == nil)
    }

    @Test func uneLectureEnRouteNeRecreePasLeCache() async throws {
        let serveur = FauxServeur()
        serveur.retenir("/api/app/v1/tasks")
        let coffre = CoffreEspion(renouvellement: "R0", journal: serveur.journal)
        let api = client(serveur, coffre: coffre, cache: cache)
        let lecture = Task { await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>) }
        try await serveur.attendre("/api/app/v1/tasks")
        await api.deconnecter()
        serveur.liberer("/api/app/v1/tasks")
        let r = await lecture.value
        #expect(r.erreur is CancellationError)
        #expect(r.valeurs.isEmpty)
        #expect(!FileManager.default.fileExists(atPath: cache.dossier.path), "même le dossier ne revient pas")
    }

    /// Un geste du premier compte échoue quand le second est déjà là : abandonné, pas « hors ligne ».
    @Test func unePanneApresLaDeconnexionEstUnAbandon() async throws {
        let serveur = FauxServeur()
        let chemin = "/api/app/v1/minuteur/pause"
        serveur.retenir(chemin)
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0", journal: serveur.journal), cache: cache)
        let geste = Task { let _: Echo = try await api.ecrire(.post, "/minuteur/pause", Vide()) }
        try await serveur.attendre(chemin)
        await api.deconnecter()
        try await api.connecter(code: "bon-code", verificateur: "v")
        serveur.coupe = true
        serveur.liberer(chemin)
        await #expect(throws: CancellationError.self) { try await geste.value }
    }

    @Test(arguments: ["/app/jeton", "/api/app/v1/tasks"]) func leCompteSuivantGardeSonJeton(retenu: String) async throws {
        let serveur = FauxServeur()
        serveur.retenir(retenu)
        let coffre = CoffreEspion(renouvellement: "R0", journal: serveur.journal)
        let api = client(serveur, coffre: coffre, cache: cache)
        let ancienne = Task { await lireTout(api.lire("/tasks", [:]) as AsyncThrowingStream<Lu<Echo>, Error>) }
        try await serveur.attendre(retenu)
        await api.deconnecter()
        // L'autre compte se connecte pendant que la réponse du premier traîne.
        serveur.neRetenirQueLesPremiers()
        try await api.connecter(code: "bon-code", verificateur: "v")
        let jeton = try #require(coffre.valeur(.renouvellement))
        serveur.liberer(retenu)
        #expect((await ancienne.value).erreur is CancellationError)
        #expect(coffre.valeur(.renouvellement) == jeton, "le jeton du nouveau compte est intact")
        #expect(!serveur.revocations.contains(jeton))
        #expect(cache.lire(cle: "/tasks") == nil, "rien de l'ancien compte dans le cache")
        #expect((await lireTout(api.lire("/notes", [:]) as AsyncThrowingStream<Lu<Echo>, Error>)).erreur == nil)
    }

    @Test(arguments: [204, 400, 404, 429, 503]) func seulUn200VautRevocation(statut: Int) async throws {
        let serveur = FauxServeur()
        serveur.statutRevocation = statut
        let coffre = CoffreEspion(renouvellement: "R0", journal: serveur.journal)
        let api = client(serveur, coffre: coffre, cache: cache)
        await api.deconnecter()
        #expect(coffre.valeur(.aRevoquer) == "R0")
    }

    @Test func deuxDeconnexionsSansReseauSeRevoquentToutesLesDeux() async throws {
        let serveur = FauxServeur()
        serveur.coupe = true
        let coffre = CoffreEspion(renouvellement: "A", journal: serveur.journal)
        let api = client(serveur, coffre: coffre, cache: cache)
        await api.deconnecter()
        try coffre.ecrire("B", .renouvellement)
        await api.deconnecter()
        serveur.coupe = false
        await api.revoquerEnAttente()
        #expect(serveur.revocations == ["A", "B"])
        #expect(coffre.valeur(.aRevoquer) == nil)
    }

    @Test func adressesEtParametres() {
        #expect(ClientAPI.url(URL(string: "https://survol.test/")!, "/api/app/v1/notes", ["q": "a+b c", "limit": "5"])?.absoluteString
                == "https://survol.test/api/app/v1/notes?limit=5&q=a%2Bb%20c")
    }
}
