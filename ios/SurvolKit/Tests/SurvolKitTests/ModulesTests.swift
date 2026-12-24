import Foundation
import Testing
@testable import SurvolKit

@Suite struct CompteurTests {
    let depart = Date(timeIntervalSince1970: 1_800_000_000)
    func compteur(_ phase: PhaseMinuteur, reste: Int, pause: Int = 300, titre: String = "Rendre le TP") -> Compteur {
        Compteur(seance: SeanceMinuteur(id: 1, phase: phase, task_id: 1, title: titre, break_s: pause, remaining_s: reste, phase_s: 1500), recue: depart)
    }
    func apres(_ secondes: TimeInterval) -> Date { depart.addingTimeInterval(secondes) }

    @Test func leResteDescendSeconde() {
        let c = compteur(.work, reste: 900)
        #expect(c.vue(a: depart)?.texte == "15:00")
        #expect(c.vue(a: apres(0.9))?.texte == "15:00")
        #expect(c.vue(a: apres(1))?.texte == "14:59")
        #expect(c.vue(a: apres(-50))?.texte == "15:00", "une horloge qui recule n'ajoute rien")
    }

    @Test func leTravailFiniPasseEnPausePuisSeFerme() {
        let c = compteur(.work, reste: 900)
        #expect(c.vue(a: apres(899))?.phase == .work)
        #expect(c.vue(a: apres(900)) == Compteur.Vue(phase: .pause, reste: 300, total: 300))
        #expect(c.vue(a: apres(1199))?.reste == 1)
        #expect(c.vue(a: apres(1200)) == nil)
        #expect(compteur(.pause, reste: 60).vue(a: apres(60)) == nil, "une pause finie n'en ouvre pas une autre")
    }

    @Test func suspendueRienNeBouge() {
        let c = compteur(.paused, reste: 900)
        #expect(c.vue(a: apres(5000))?.reste == 900)
        #expect(c.finDePhase == nil)
    }

    @Test func lAnneauVaVersLaSecondeQuiVient() {
        #expect(Compteur.Vue(phase: .work, reste: 751, total: 1500).anneau == 0.5)
        #expect(Compteur.Vue(phase: .paused, reste: 750, total: 1500).anneau == 0.5, "suspendu, il s'arrête où il est")
        #expect(Compteur.Vue(phase: .work, reste: 0, total: 1500).anneau == 0)
    }

    @Test func chaqueGesteSeMontreAvantLeServeur() throws {
        let debut = Compteur.depart(tache: 3, titre: "Rendre le TP", minutes: 25, pause: 5, a: depart)
        #expect(debut.vue(a: depart)?.texte == "25:00")
        let suspendue = try #require(debut.apres(.pause, a: apres(60)))
        #expect(suspendue.vue(a: apres(5000)) == Compteur.Vue(phase: .paused, reste: 1440, total: 1500))
        let reprise = try #require(suspendue.apres(.resume, a: apres(5000)))
        #expect(reprise.vue(a: apres(5010))?.reste == 1430)
        #expect(reprise.apres(.extend, a: apres(5010))?.vue(a: apres(5010)) == Compteur.Vue(phase: .work, reste: 1730, total: 1800))
        #expect(debut.apres(.extend, a: apres(1600))?.vue(a: apres(1600)) == Compteur.Vue(phase: .work, reste: 300, total: 300), "la pause redevient du travail")
        #expect(debut.apres(.done, a: apres(1600))?.seance.phase == .pause)
        #expect(debut.apres(.stop, a: apres(60)) == nil)
        #expect(debut.apres(.extend, a: apres(1800)) == nil, "déjà finie")
    }

    @Test func leTexteCommeLeSite() {
        #expect(Compteur.Vue(phase: .work, reste: 65, total: 65).texte == "01:05")
        #expect(Compteur.Vue(phase: .work, reste: 7200, total: 7200).texte == "120:00")
    }

    @Test func uneNotificationALaFinDuTravailSeulement() {
        let fin = Rappels.finDeSeance(compteur(.work, reste: 900), discret: false, maintenant: apres(10))
        #expect(fin?.date == apres(900))
        #expect(fin?.titre == "Séance terminée")
        #expect(fin?.texte == "Rendre le TP")
        #expect(Rappels.finDeSeance(compteur(.work, reste: 900), discret: true, maintenant: depart)?.texte == "")
        #expect(Rappels.finDeSeance(compteur(.paused, reste: 900), discret: false, maintenant: depart) == nil)
        #expect(Rappels.finDeSeance(compteur(.pause, reste: 60), discret: false, maintenant: depart) == nil)
        #expect(Rappels.finDeSeance(compteur(.work, reste: 900), discret: false, maintenant: apres(900)) == nil)
        #expect(Rappels.finDeSeance(nil, discret: false, maintenant: depart) == nil)
    }

    @Test func lEcranVerrouilleMontreLeTravailSeulement() throws {
        let marche = try #require(compteur(.work, reste: 900).affichee(a: apres(10), discret: false))
        #expect(marche == SeanceAffichee(titre: "Rendre le TP", debut: apres(-600), fin: apres(900), pause: nil))
        #expect(compteur(.work, reste: 900).affichee(a: depart, discret: true)?.titre == "", "le titre ne sort pas de l'app")
        let suspendue = try #require(compteur(.paused, reste: 900).affichee(a: apres(5000), discret: false))
        #expect(suspendue.pause == apres(5000))
        #expect(suspendue.fin == apres(5900), "il reste toujours 15 minutes")
        #expect(compteur(.work, reste: 2000).affichee(a: depart, discret: false)?.debut == depart)
        #expect(compteur(.work, reste: 900).affichee(a: apres(900), discret: false) == nil, "la pause qui suit")
        #expect(compteur(.pause, reste: 60).affichee(a: depart, discret: false) == nil)
        #expect(compteur(.work, reste: 900).affichee(a: apres(5000), discret: false) == nil)
        // Ce que l'app envoie à iOS revient tel quel dans le widget.
        #expect(try JSONDecoder().decode(SeanceAffichee.self, from: JSONEncoder().encode(suspendue)) == suspendue)
    }

    @Test func laReponseDuServeurSeLit() throws {
        let brut = #"{"now":"2027-01-13T09:41:00+01:00","session":{"id":1,"phase":"break","task_id":null,"title":"","space_id":2,"duration_s":1500,"break_s":300,"remaining_s":200,"elapsed_s":100,"phase_s":300,"ends_at":"2027-01-13T09:44:20+01:00"}}"#
        #expect(try JSONDecoder().decode(EtatMinuteur.self, from: Data(brut.utf8)).session?.phase == .pause)
        #expect(try JSONDecoder().decode(EtatMinuteur.self, from: Data(#"{"now":"x","session":null}"#.utf8)).session == nil)
    }
}

@Suite struct SeanceFichesTests {
    func fiche(_ id: Int, vue: Int = 0) -> FicheSeance { FicheSeance(id: id, deck: "Réseaux", question: "Q\(id)", answer: "R\(id)", seen_at: vue) }

    @Test func uneFicheALaFoisPuisLeBilan() {
        var s = SeanceFiches(fiches: [fiche(1), fiche(2), fiche(3)])
        #expect(s.courante?.id == 1)
        s.repondre(sait: true)
        #expect(s.courante?.id == 2)
        s.repondre(sait: false)
        s.repondre(sait: true)
        #expect(s.courante == nil)
        #expect(s.bilan == "3 fiches revues : 2 sues, 1 à revoir.")
        s.repondre(sait: true)
        #expect(s.faites == 3, "répondre après la fin ne compte pas")
    }

    // MARK: Reprendre une séance

    private func gardee(_ retournee: Bool = true) -> SeanceGardee {
        var s = SeanceFiches(fiches: [fiche(1), fiche(2), fiche(3), fiche(4)])
        s.repondre(sait: true)
        s.repondre(sait: false)
        return SeanceGardee(compte: 1, espace: "ecole", jour: Jour("2027-01-13")!, seance: s, retournee: retournee)
    }

    @Test func laSeanceReprendLaOuElleSEstArretee() throws {
        let dossier = dossierTemporaire()
        defer { try? FileManager.default.removeItem(at: dossier) }
        let file = FileEnAttente<SeanceGardee>(dossier: dossier)
        try file.garder(gardee())
        let lue = try #require(file.toutes(compte: 1).first)
        let reprise = try #require(lue.reprise(espace: "ecole", jour: Jour("2027-01-13")!, aFaire: [fiche(3), fiche(4), fiche(2, vue: 9)]))
        #expect(reprise == gardee(), "même fiche, même côté, même compte")
        #expect(reprise.seance.courante?.id == 3)
        #expect(file.toutes(compte: 2).isEmpty, "un autre compte ne la voit pas")
    }

    @Test func demainOuAilleursElleNeSeReprendPas() {
        #expect(gardee().reprise(espace: "ecole", jour: Jour("2027-01-14")!, aFaire: [fiche(3), fiche(4)]) == nil)
        #expect(gardee().reprise(espace: "perso", jour: Jour("2027-01-13")!, aFaire: [fiche(3), fiche(4)]) == nil)
    }

    @Test func ceQuiAChangeAilleursNeSeReposePas() throws {
        // La 3 a eu sa réponse sur un autre appareil : la 4 vient, du côté de la question.
        let reprise = try #require(gardee().reprise(espace: "ecole", jour: Jour("2027-01-13")!, aFaire: [fiche(3, vue: 50), fiche(4)]))
        #expect(reprise.seance.courante?.id == 4)
        #expect(!reprise.retournee)
        #expect(reprise.seance.fiches.count == 3)
        #expect(gardee().reprise(espace: "ecole", jour: Jour("2027-01-13")!, aFaire: []) == nil, "plus rien à faire")
    }

    @Test func quandLesFichesReviennent() {
        func carte(_ id: Int, _ jour: String?) -> Fiche { Fiche(id: id, deck: 1, question: "Q", answer: "R", step: 1, due_on: jour.flatMap { Jour($0) }) }
        let fiches = [carte(1, "2027-01-16"), carte(2, "2027-01-13"), carte(3, "2027-01-14"), carte(4, "2027-01-14"), carte(5, "2027-01-14"), carte(6, nil), carte(7, "2027-01-10")]
        let retours = RetourDeFiches.parJour(fiches, vues: [1, 2, 3, 4, 6, 7], aujourdhui: Jour("2027-01-13")!)
        #expect(retours.map(\.jour.description) == ["2027-01-13", "2027-01-14", "2027-01-16"])
        #expect(retours.map(\.nombre) == [2, 2, 1], "la 5 n'était pas dans la séance")
    }

    @Test func uneFicheRepondueHorsConnexionNeRevientPas() throws {
        let attente = ReponsesEnAttente(dossier: dossierTemporaire())
        defer { attente.effacerTout() }
        try attente.garder(ReponseFiche(compte: 1, fiche: 1, seen_at: 0, known: true))
        #expect(attente.restantes([fiche(1), fiche(2)], compte: 1).map(\.id) == [2])
        #expect(attente.restantes([fiche(1, vue: 50)], compte: 1).map(\.id) == [1], "le serveur la propose de nouveau")
        #expect(attente.restantes([fiche(1)], compte: 2).map(\.id) == [1], "un autre compte")
        attente.effacerTout()
        #expect(attente.toutes(compte: 1).isEmpty)
    }

    // MARK: Annuler la dernière réponse

    @Test func annulerReprendLaDerniereReponse() {
        var s = SeanceFiches(fiches: [fiche(1), fiche(2), fiche(3)])
        s.repondre(sait: true)
        s.repondre(sait: false)
        s.annuler(sait: false)
        #expect(s.courante?.id == 2)
        #expect(s.sues == 1 && s.aRevoir == 0)
        #expect(s.vues == [1])
        s.annuler(sait: true)
        #expect(s.faites == 0)
        s.annuler(sait: true)
        s.annuler(sait: false)
        #expect(s.faites == 0, "rien à reprendre")
    }

    @Test func laRetenueNeGardeQuUneReponse() {
        let a = ReponseFiche(compte: 1, fiche: 1, seen_at: 0, known: true)
        let b = ReponseFiche(compte: 1, fiche: 2, seen_at: 0, known: false)
        let retenue = ReponseRetenue()
        retenue.retenir(a)
        #expect(retenue.retient(a))
        retenue.retenir(b)
        #expect(!retenue.retient(a), "la précédente est libérée")
        #expect(retenue.reprendre() == b)
        #expect(retenue.reprendre() == nil, "une seule annulation")
        retenue.retenir(a)
        retenue.liberer()
        #expect(!retenue.retient(a))
        #expect(retenue.reprendre() == nil, "partie : plus d'annulation")
    }

    private func envois(_ serveur: FauxServeur, _ fiche: Int) -> Int {
        serveur.journal.tout.count { $0.hasSuffix("POST /api/app/v1/revisions/cards/\(fiche)/answer") }
    }

    @Test func uneReponseRetenueResteSurLeDisqueEtNePartPas() async throws {
        let serveur = FauxServeur()
        let dossier = dossierTemporaire()
        defer { try? FileManager.default.removeItem(at: dossier) }
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0"), cache: Cache(dossier: dossier.appendingPathComponent("cache")))
        let attente = ReponsesEnAttente(dossier: dossier.appendingPathComponent("reponses"))
        let avant = ReponseFiche(compte: 1, fiche: 1, seen_at: 0, known: true)
        let derniere = ReponseFiche(compte: 1, fiche: 2, seen_at: 0, known: false)
        let retenue = ReponseRetenue()
        retenue.retenir(derniere)
        try attente.garder(avant)
        try attente.garder(derniere)

        try await attente.envoyer(client: api, compte: 1, retenue: retenue)
        #expect(attente.toutes(compte: 1) == [derniere], "l'autre est partie, la dernière attend sur le disque")
        #expect(envois(serveur, 1) == 1)
        #expect(envois(serveur, 2) == 0)

        // L'app tuée puis relancée : la mémoire est vide, la réponse part avec les autres.
        try await attente.envoyer(client: api, compte: 1, retenue: ReponseRetenue())
        #expect(attente.toutes(compte: 1).isEmpty)
        #expect(envois(serveur, 2) == 1)
    }

    @Test func uneReponseAnnuleeEtRedonneeNEnvoieQuUneReponse() async throws {
        let serveur = FauxServeur()
        let dossier = dossierTemporaire()
        defer { try? FileManager.default.removeItem(at: dossier) }
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0"), cache: Cache(dossier: dossier.appendingPathComponent("cache")))
        let attente = ReponsesEnAttente(dossier: dossier.appendingPathComponent("reponses"))
        let retenue = ReponseRetenue()
        let sue = ReponseFiche(compte: 1, fiche: 1, seen_at: 5, known: true)
        retenue.retenir(sue)
        try attente.garder(sue)
        // Un envoi qui passe pendant ce temps (le réveil de l'app) ne la prend pas.
        try await attente.envoyer(client: api, compte: 1, retenue: retenue)
        #expect(envois(serveur, 1) == 0)

        // « Annuler », puis l'autre réponse à la même fiche.
        attente.oublier(sue)
        #expect(retenue.reprendre() == sue)
        #expect(attente.toutes(compte: 1).isEmpty)
        let revue = ReponseFiche(compte: 1, fiche: 1, seen_at: 5, known: false)
        retenue.retenir(revue)
        try attente.garder(revue)
        #expect(attente.toutes(compte: 1) == [revue], "un seul fichier, la nouvelle réponse")

        // La séance finit : elle part, une seule fois.
        retenue.liberer()
        try await attente.envoyer(client: api, compte: 1, retenue: retenue)
        try await attente.envoyer(client: api, compte: 1, retenue: retenue)
        #expect(envois(serveur, 1) == 1)
        #expect(attente.toutes(compte: 1).isEmpty)
    }

    /// L'envoi a déjà lu la liste [1, 2] et attend le serveur pour la 1 : la 2, annulée, ne part pas. Redonnée autrement
    /// pendant ce temps, seule la nouvelle réponse part, au tour suivant.
    @Test(arguments: [false, true]) func annulerPendantUnEnvoi(redonnee: Bool) async throws {
        let serveur = FauxServeur()
        let dossier = dossierTemporaire()
        defer { try? FileManager.default.removeItem(at: dossier) }
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0"), cache: Cache(dossier: dossier.appendingPathComponent("cache")))
        let attente = ReponsesEnAttente(dossier: dossier.appendingPathComponent("reponses"))
        let retenue = ReponseRetenue()
        let sue = ReponseFiche(compte: 1, fiche: 2, seen_at: 5, known: true)
        let revue = ReponseFiche(compte: 1, fiche: 2, seen_at: 5, known: false)
        try attente.garder(ReponseFiche(compte: 1, fiche: 1, seen_at: 0, known: true))
        retenue.retenir(sue)
        try attente.garder(sue)

        let premiere = "/api/app/v1/revisions/cards/1/answer"
        serveur.retenir(premiere)
        let envoi = Task { try await attente.envoyer(client: api, compte: 1, retenue: retenue) }
        try await serveur.attendre(premiere)
        attente.oublier(sue)
        #expect(retenue.reprendre() == sue)
        // Écrite et déjà libérée : seul le contenu du fichier dit que ce n'est plus la même.
        if redonnee { try attente.garder(revue) }
        serveur.liberer(premiere)
        try await envoi.value
        #expect(envois(serveur, 1) == 1)
        #expect(envois(serveur, 2) == 0, "la réponse annulée est partie")
        #expect(attente.toutes(compte: 1) == (redonnee ? [revue] : []))

        try await attente.envoyer(client: api, compte: 1, retenue: retenue)
        #expect(envois(serveur, 2) == (redonnee ? 1 : 0))
        #expect(attente.toutes(compte: 1).isEmpty)
    }

    @Test func lesReponsesPartentAuRetourDuReseau() async throws {
        let serveur = FauxServeur()
        let dossier = dossierTemporaire()
        defer { try? FileManager.default.removeItem(at: dossier) }
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0"), cache: Cache(dossier: dossier.appendingPathComponent("cache")))
        let attente = ReponsesEnAttente(dossier: dossier.appendingPathComponent("reponses"))
        for n in 1...3 { try attente.garder(ReponseFiche(compte: n == 3 ? 2 : 1, fiche: n, seen_at: 0, known: true)) }

        serveur.statutApi = 503
        await #expect(throws: ErreurSurvol.self) { try await attente.envoyer(client: api, compte: 1) }
        #expect(attente.toutes(compte: 1).count == 2, "rien ne se perd")

        serveur.statutApi = 403
        await #expect(throws: ErreurSurvol.self) { try await attente.envoyer(client: api, compte: 1) }
        #expect(attente.toutes(compte: 1).count == 2, "lecture seule : on garde")

        serveur.statutApi = nil
        try await attente.envoyer(client: api, compte: 1)
        #expect(attente.toutes(compte: 1).isEmpty)
        #expect(attente.toutes(compte: 2).count == 1, "jamais celles d'un autre compte")
    }

    @Test func uneFicheSupprimeeNeBloquePasLesAutres() async throws {
        let serveur = FauxServeur()
        serveur.statutApi = 404
        let dossier = dossierTemporaire()
        defer { try? FileManager.default.removeItem(at: dossier) }
        let api = client(serveur, coffre: CoffreEspion(renouvellement: "R0"), cache: Cache(dossier: dossier.appendingPathComponent("cache")))
        let attente = ReponsesEnAttente(dossier: dossier.appendingPathComponent("reponses"))
        for n in 1...2 { try attente.garder(ReponseFiche(compte: 1, fiche: n, seen_at: 0, known: false)) }
        try await attente.envoyer(client: api, compte: 1)
        #expect(attente.toutes(compte: 1).isEmpty)
    }
}

/// Les modules en mode d'essai, par le vrai client.
@Suite struct EssaiModulesTests {
    let horloge = Horloge(Horodatage("2027-01-13T09:41:00+01:00")!.date)

    func api() -> ClientAPI {
        let horloge = horloge
        return ClientAPI(base: URL(string: "https://essai.test")!, transport: TransportEssai(maintenant: { horloge.maintenant }),
                         coffre: CoffreMemoire(renouvellement: "essai"), cache: Cache(dossier: dossierTemporaire()), maintenant: { horloge.maintenant })
    }

    func lire<T: Codable & Sendable>(_ a: ClientAPI, _ chemin: String, _ type: T.Type) async throws -> T {
        let (valeurs, erreur) = await lireTout(a.lire(chemin, [:]) as AsyncThrowingStream<Lu<T>, Error>)
        if let erreur { throw erreur }
        return try #require(valeurs.last).valeur
    }

    @Test func uneSeanceCompleteAvecUneFicheARevoir() async throws {
        let a = api()
        let paquets = try await lire(a, "/revisions/decks", [Paquet].self)
        #expect(paquets.map(\.cards) == [5, 0])
        let seance = try await lire(a, "/revisions/session", SeanceRevisions.self)
        let comptes: [Int] = [seance.due, seance.new, seance.cards.count]
        #expect(comptes == [2, 2, 4])
        let attente = ReponsesEnAttente(dossier: dossierTemporaire())
        for fiche in seance.cards {
            try attente.garder(ReponseFiche(compte: 1, fiche: fiche.id, seen_at: fiche.seen_at, known: fiche.id != 2))
        }
        try await attente.envoyer(client: a, compte: 1)
        let suite = try await lire(a, "/revisions/session", SeanceRevisions.self)
        #expect(suite.cards.map(\.id) == [2])
        #expect(suite.cards.first?.seen_at != 0)
    }

    @Test func unPaquetEtSesFiches() async throws {
        let a = api()
        let paquet: Paquet = try await a.ecrire(.post, "/revisions/decks", NouveauPaquet(name: "Droit", space: "ecole"))
        let fiche: Fiche = try await a.ecrire(.post, "/revisions/decks/\(paquet.id)/cards", TexteFiche(question: "RGPD ?", answer: "2018"))
        let _: Fiche = try await a.ecrire(.patch, "/revisions/cards/\(fiche.id)", TexteFiche(question: "RGPD ?", answer: "25 mai 2018"))
        #expect(try await lire(a, "/revisions/decks/\(paquet.id)/cards", [Fiche].self).map(\.answer) == ["25 mai 2018"])
        try await a.supprimer("/revisions/decks/\(paquet.id)")
        #expect(try await lire(a, "/revisions/decks", [Paquet].self).count == 2)
    }

    @Test func leMinuteurDuDepartALaTacheFaite() async throws {
        let a = api()
        #expect(try await lire(a, "/minuteur", EtatMinuteur.self).session == nil)
        let depart: EtatMinuteur = try await a.ecrire(.post, "/minuteur/start", DepartMinuteur(task_id: 1, minutes: 25, break_minutes: 5))
        #expect(depart.session?.remaining_s == 1500)
        await #expect(throws: ErreurSurvol.conflit) {
            let _: EtatMinuteur = try await a.ecrire(.post, "/minuteur/start", DepartMinuteur(minutes: 10, break_minutes: 5))
        }
        horloge.avancer(60)
        let pause: EtatMinuteur = try await a.ecrire(.post, "/minuteur/pause", Vide())
        #expect(pause.session?.phase == .paused)
        #expect(pause.session?.remaining_s == 1440)
        horloge.avancer(600)
        let _: EtatMinuteur = try await a.ecrire(.post, "/minuteur/resume", Vide())
        let plus: EtatMinuteur = try await a.ecrire(.post, "/minuteur/extend", Vide())
        #expect(plus.session?.remaining_s == 1740)
        horloge.avancer(1740)
        #expect(try await lire(a, "/minuteur", EtatMinuteur.self).session?.phase == .pause)
        let _: EtatMinuteur = try await a.ecrire(.post, "/minuteur/done", Vide())
        let fin: EtatMinuteur = try await a.ecrire(.post, "/minuteur/stop", Vide())
        #expect(fin.session == nil)
    }

    @Test func unModuleEteintRepond404EtMoiSuit() async throws {
        let a = api()
        let _: Vide = try await a.ecrire(.put, "/settings/modules/minuteur", ["enabled": false])
        #expect(try await lire(a, "/moi", Moi.self).modules_coupes.contains("minuteur"))
        await #expect(throws: ErreurSurvol.refus(code: 404, message: "module coupé pour ce compte (Réglages › Modules)")) {
            let _: EtatMinuteur = try await a.ecrire(.post, "/minuteur/stop", Vide())
        }
        let _: Vide = try await a.ecrire(.put, "/settings/modules/minuteur", ["enabled": true])
        #expect(try await lire(a, "/minuteur", EtatMinuteur.self).session == nil)
    }
}
