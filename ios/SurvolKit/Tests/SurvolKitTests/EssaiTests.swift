import Foundation
import Testing
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import SurvolKit

/// Les JSON d'essai d'Inès, lus par le vrai transport et décodés par les vrais modèles.
@Suite struct EssaiTests {
    /// Mercredi 13 janvier 2027, 09 h 41 à Paris : le jour de référence des fichiers.
    let maintenant = Horodatage("2027-01-13T09:41:00+01:00")!.date

    func api(_ t: TransportEssai, maintenant: Date? = nil) -> ClientAPI {
        let d = dossierTemporaire()
        let date = maintenant ?? self.maintenant
        return ClientAPI(base: URL(string: "https://essai.test")!, transport: t, coffre: CoffreMemoire(renouvellement: "essai"),
                         cache: Cache(dossier: d), maintenant: { date })
    }

    func lire<T: Codable & Sendable>(_ a: ClientAPI, _ chemin: String, _ query: [String: String] = [:], _ type: T.Type) async throws -> T {
        var dernier: T?
        for try await v in a.lire(chemin, query) as AsyncThrowingStream<Lu<T>, Error> { dernier = v.valeur }
        return try #require(dernier)
    }

    @Test func tousLesFichiersSeDecodent() async throws {
        let t = TransportEssai(maintenant: { maintenant })
        let a = api(t)
        let taches = try await lire(a, "/tasks", ["status": "all"], [Tache].self)
        #expect(taches.count == 14)
        let ouvertes = try await lire(a, "/tasks", [:], [Tache].self)
        #expect(Set(ouvertes.map(\.id)) == Set(taches.filter { $0.status != .done }.map(\.id)))
        #expect(try await lire(a, "/notes", ["limit": "100"], [ResumeNote].self).isEmpty == false)
        #expect(try await lire(a, "/spaces", [:], [Espace].self).isEmpty == false)
        #expect(try await lire(a, "/files", [:], [Fichier].self).isEmpty == false)
        #expect(try await lire(a, "/folders", [:], [Dossier].self).isEmpty == false)
        #expect(try await lire(a, "/moi", [:], Moi.self).version_min == "1.0")
        #expect(try await lire(a, "/settings", [:], Reglages.self).mobile_tabs == ["tasks", "calendar", "notes", "files"])
        #expect(try await lire(a, "/spaces/perso/dashboard", [:], TableauDeBord.self).space == "perso")
        #expect(try await lire(a, "/events/1", [:], EvenementPerso.self).title == "Dentiste")
        for n in [1, 2, 4, 7] { #expect(try await lire(a, "/notes/\(n)", [:], Note.self).id == n) }
    }

    @Test func lesDatesSontDecaleesPourQueLeJourDeReferenceSoitAujourdhui() async throws {
        let ref = Horodatage("2027-01-13T09:41:00+01:00")!.date
        // Les fichiers parlent du mercredi 13 janvier 2027 ; ici « aujourd'hui » est le mardi 22 décembre 2026,
        // soit 22 jours plus tôt, et 3 semaines plus tôt pour l'agenda.
        let aujourdhui = Horodatage("2026-12-22T09:41:00+01:00")!.date
        let a = api(TransportEssai(maintenant: { aujourdhui }), maintenant: aujourdhui)
        let evenement = try await lire(a, "/events/1", [:], EvenementPerso.self)
        #expect(evenement.start.description == "2026-12-23T18:15:00+01:00", "même heure locale, même jour de la semaine")
        let sansDecalage = try await lire(api(TransportEssai(maintenant: { ref })), "/events/1", [:], EvenementPerso.self)
        #expect(sansDecalage.start.description == "2027-01-13T18:15:00+01:00", "le jour de référence : rien ne bouge")
        // Les échéances aussi, en AAAA-MM-JJ.
        let t0 = try await lire(api(TransportEssai(maintenant: { ref })), "/tasks", ["status": "all"], [Tache].self)
        let t1 = try await lire(a, "/tasks", ["status": "all"], [Tache].self)
        #expect(t0.count == t1.count)
        #expect(zip(t0, t1).allSatisfy { paire in
            guard let avant = paire.0.due_date else { return paire.1.due_date == nil }
            return paire.1.due_date.map { avant.jours(jusqua: $0) == -22 } ?? false
        })
    }

    @Test(arguments: ["2026-12-21", "2026-12-22", "2026-12-27", "2027-07-14"])
    func lAgendaGardeSesJoursEtLesTachesLeurRetard(jour: String) async throws {
        let ref = Horodatage("2027-01-13T09:41:00+01:00")!.date
        let aujourdhui = Paris.debut(Jour(jour)!, heure: Heure("09:41")!)
        let avant = api(TransportEssai(maintenant: { ref })), apres = api(TransportEssai(maintenant: { aujourdhui }), maintenant: aujourdhui)
        // Toute la semaine de référence se retrouve dans la semaine en cours, cours pour cours.
        func semaine(_ a: ClientAPI, _ j: Jour) async throws -> [String] {
            let de = j.lundi, a7 = de.ajouter(jours: 6)
            return try await lire(a, "/calendar", ["from": de.description, "to": a7.description], [Evenement].self)
                .map { "\($0.start.jour.jourDeSemaine) \($0.start.heure) \($0.title)" }
        }
        let attendue = try await semaine(avant, Jour("2027-01-13")!)
        #expect(!attendue.isEmpty)
        #expect(try await semaine(apres, Jour(jour)!) == attendue)
        // Une tâche due aujourd'hui, ou en retard, le reste ; une répétition tombe le jour de l'échéance.
        let t0 = try await lire(avant, "/tasks", ["status": "all"], [Tache].self)
        let t1 = try await lire(apres, "/tasks", ["status": "all"], [Tache].self)
        #expect(t0.map { $0.due_date.map { Jour("2027-01-13")!.jours(jusqua: $0) } } == t1.map { $0.due_date.map { Jour(jour)!.jours(jusqua: $0) } })
        for t in t1 where t.repeat?.hasPrefix("weekly:") == true { #expect(t.repeat == "weekly:\(t.due_date!.jourDeSemaine)") }
    }

    @Test func heureLocaleGardeeAcrossUnChangementDHeure() async throws {
        // Du 13 janvier au 14 juillet (deux mercredis), Paris passe de +01:00 à +02:00 : « 18:15 » reste « 18:15 ».
        let juillet = Horodatage("2027-07-13T09:41:00+02:00")!.date
        let a = api(TransportEssai(maintenant: { juillet }), maintenant: juillet)
        #expect(try await lire(a, "/events/1", [:], EvenementPerso.self).start.description == "2027-07-14T18:15:00+02:00")
    }

    @Test func leCalendrierFiltreFromEtTo() async throws {
        let a = api(TransportEssai(maintenant: { maintenant }))
        let jour = try await lire(a, "/calendar", ["from": "2027-01-13", "to": "2027-01-13"], [Evenement].self)
        #expect(!jour.isEmpty)
        #expect(jour.allSatisfy { $0.couvre(Jour("2027-01-13")!) })
        let semaine = try await lire(a, "/calendar", ["from": "2027-01-11", "to": "2027-01-17"], [Evenement].self)
        #expect(semaine.count >= jour.count)
        #expect(semaine.allSatisfy { $0.jours().contains { (Jour("2027-01-11")!...Jour("2027-01-17")!).contains($0) } })
        let vide = try await lire(a, "/calendar", ["from": "2030-01-01", "to": "2030-01-02"], [Evenement].self)
        #expect(vide.isEmpty)
        let parDefaut = try await lire(a, "/calendar", [:], [Evenement].self)
        #expect(parDefaut.allSatisfy { $0.start.jour <= Jour("2027-01-19")! }, "sans from ni to : aujourd'hui et 6 jours")
    }

    @Test func lesEcrituresResteEnMemoire() async throws {
        let a = api(TransportEssai(maintenant: { maintenant }))
        // Créer une tâche : elle est datée d'aujourd'hui, et elle revient à la lecture suivante.
        let nouvelle: Tache = try await a.ecrire(.post, "/tasks", NouvelleTache(title: "Appeler le tuteur", space: "ecole"))
        #expect(nouvelle.due_date == Jour("2027-01-13"))
        #expect(try await lire(a, "/tasks", [:], [Tache].self).contains { $0.id == nouvelle.id })
        // La cocher.
        let faite: Tache = try await a.ecrire(.patch, "/tasks/\(nouvelle.id)", ModifTache(done: true))
        #expect(faite.done && faite.status == .done && faite.done_at != nil)
        #expect(try await lire(a, "/tasks", [:], [Tache].self).contains { $0.id == nouvelle.id } == false, "faite : plus dans « ouvertes »")
        #expect(try await lire(a, "/tasks", ["status": "done"], [Tache].self).contains { $0.id == nouvelle.id })
        // Retirer son jour (null explicite), puis la supprimer.
        let sansJour: Tache = try await a.ecrire(.patch, "/tasks/\(nouvelle.id)", ModifTache(due_date: .nul))
        #expect(sansJour.due_date == nil && sansJour.due_time == nil)
        try await a.supprimer("/tasks/\(nouvelle.id)")
        #expect(try await lire(a, "/tasks", ["status": "all"], [Tache].self).contains { $0.id == nouvelle.id } == false)
    }

    @Test func notesEtEvenementsSeModifient() async throws {
        let a = api(TransportEssai(maintenant: { maintenant }))
        let note: Note = try await a.ecrire(.post, "/notes", NouvelleNote(title: "Idée", body_md: "Bonjour", space: "perso"))
        #expect(try await lire(a, "/notes", [:], [ResumeNote].self).first?.id == note.id)
        let ajoutee: Note = try await a.ecrire(.patch, "/notes/\(note.id)", ModifNote(append: "Suite"))
        #expect(ajoutee.body_md == "Bonjour\n\nSuite")
        #expect(ajoutee.revision == 1)
        await #expect(throws: ErreurSurvol.conflit) { let _: Note = try await a.ecrire(.patch, "/notes/\(note.id)", ModifNote(body_md: "x", revision: 0)) }
        let ok: Note = try await a.ecrire(.patch, "/notes/\(note.id)", ModifNote(body_md: "x", revision: 1))
        #expect(ok.body_md == "x")
        try await a.supprimer("/notes/\(note.id)")
        let _: Vide = try await a.ecrire(.post, "/trash/note/\(note.id)/restore", Vide())
        #expect(try await lire(a, "/notes/\(note.id)", [:], Note.self).title == note.title)
        try await a.supprimer("/notes/\(note.id)")
        await #expect(throws: ErreurSurvol.refus(code: 404, message: "note introuvable")) { let _: Note = try await a.ecrire(.patch, "/notes/\(note.id)", ModifNote(title: "y")) }

        let e: EvenementPerso = try await a.ecrire(.post, "/events", CorpsEvenement(title: "Révisions", date: Jour("2027-01-14")!, start: Heure("14:00"), end: Heure("16:00"), space: "perso"))
        #expect(e.start.description == "2027-01-14T14:00:00+01:00")
        let vus = try await lire(a, "/calendar", ["from": "2027-01-14", "to": "2027-01-14"], [Evenement].self)
        #expect(vus.contains { $0.title == "Révisions" && $0.event == e.id })
        let deplace: EvenementPerso = try await a.ecrire(.patch, "/events/\(e.id)", CorpsEvenement(start: Heure("15:00"), end: Heure("17:00")))
        #expect(deplace.start.heure == Heure("15:00"))
        try await a.supprimer("/events/\(e.id)")
        #expect(try await lire(a, "/calendar", ["from": "2027-01-14", "to": "2027-01-14"], [Evenement].self).contains { $0.title == "Révisions" } == false)
    }

    @Test func sousTachesEtReglages() async throws {
        let a = api(TransportEssai(maintenant: { maintenant }))
        let t = try await lire(a, "/tasks", [:], [Tache].self)[0]
        struct Titre: Encodable, Sendable { let title: String }
        let avec: Tache = try await a.ecrire(.post, "/tasks/\(t.id)/items", Titre(title: "Nouvelle étape"))
        #expect(avec.items.count == t.items.count + 1)
        let r: Reglages = try await a.ecrire(.patch, "/settings", ["theme": "dark"])
        #expect(r.theme == "dark")
        #expect(try await lire(a, "/settings", [:], Reglages.self).theme == "dark")
    }

    @Test func connexionEtErreursDuTransportEssai() async throws {
        let a = api(TransportEssai(maintenant: { maintenant }))
        await #expect(throws: ErreurSurvol.refus(code: 404, message: "page introuvable")) { let _: Echo = try await lire(a, "/n-importe-quoi", [:], Echo.self) }
        await #expect(throws: ErreurSurvol.refus(code: 403, message: "Mode d'essai : l'éditeur a besoin du serveur.")) {
            let _: BilletEditeur = try await a.ecrire(.post, "/notes/1/editeur", Vide())
        }
        // Le transport répond aussi à la connexion et à la révocation.
        try await a.connecter(code: "x", verificateur: "y")
        await a.deconnecter()
    }

    @Test func laRechercheFiltre() async throws {
        let a = api(TransportEssai(maintenant: { maintenant }))
        let notes = try await lire(a, "/notes", ["q": "powershell"], [ResumeNote].self)
        #expect(notes.contains { $0.title == "Mémo PowerShell" } && notes.count < 9)
        #expect(try await lire(a, "/files", ["q": "schema"], [Fichier].self).map(\.name) == ["Schéma du labo réseau.png"])
    }

    @Test func decalageDuTexte() {
        #expect(Decalage.decaler("2027-01-13", -22) == "2026-12-22")
        #expect(Decalage.decaler("2027-01-13T09:00:00+01:00", 182) == "2027-07-14T09:00:00+02:00")
        #expect(Decalage.decaler("Dentiste", 5) == "Dentiste")
        #expect(Decalage.repetition("weekly:3", -22) == "weekly:2")
        #expect(Decalage.repetition("weekly:1,7", 1) == "weekly:1,2")
        #expect(Decalage.repetition("monthly:15", 1) == "monthly:15")
        #expect(Decalage.decaler("2027-01-13 midi", 5) == "2027-01-13 midi")
    }
}
