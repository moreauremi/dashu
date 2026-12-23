import Foundation
import Testing
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import SurvolKit

/// Le vrai mode d'essai, derrière un réseau qui tombe quand on veut.
private final class ReseauCapricieux: Transport, @unchecked Sendable {
    /// `bute` : 500, seulement pour la création de cette tâche. `modificationsEnPanne` : 500 à chaque `PATCH`.
    enum Panne { case aucune, coupe, reponsePerdue, statut(Int), bute(String), modificationsEnPanne }

    private let interne: TransportEssai
    private let verrou = NSLock()
    private var _panne = Panne.aucune
    private var _creations = 0
    private var _pendant: (@Sendable () async -> Void)?

    init(maintenant: Date) { interne = TransportEssai(maintenant: { maintenant }) }

    private func avecVerrou<T>(_ f: () -> T) -> T { verrou.lock(); defer { verrou.unlock() }; return f() }
    var panne: Panne { get { avecVerrou { _panne } } set { avecVerrou { _panne = newValue } } }
    /// Les `POST /tasks` partis.
    var creations: Int { avecVerrou { _creations } }
    /// Fait une fois, quand le serveur a créé la tâche et que l'app ne le sait pas encore.
    func pendantLaCreation(_ f: @escaping @Sendable () async -> Void) { avecVerrou { _pendant = f } }

    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        guard let chemin = r.url?.path, chemin.hasPrefix("/api") else { return try await interne.envoyer(r) }
        let creation = r.httpMethod == "POST" && chemin.hasSuffix("/tasks")
        switch panne {
        case .coupe: throw URLError(.notConnectedToInternet)
        case .statut(let code): return (Data(#"{"error":"title trop long"}"#.utf8), HTTPURLResponse(url: r.url!, statusCode: code, httpVersion: nil, headerFields: nil)!)
        case .bute(let titre) where creation && String(decoding: r.httpBody ?? Data(), as: UTF8.self).contains(titre):
            return (Data("{}".utf8), HTTPURLResponse(url: r.url!, statusCode: 500, httpVersion: nil, headerFields: nil)!)
        case .modificationsEnPanne where r.httpMethod == "PATCH":
            return (Data("{}".utf8), HTTPURLResponse(url: r.url!, statusCode: 500, httpVersion: nil, headerFields: nil)!)
        case .aucune, .reponsePerdue, .bute, .modificationsEnPanne: break
        }
        let reponse = try await interne.envoyer(r)
        guard creation else { return reponse }
        let pendant = avecVerrou { () -> (@Sendable () async -> Void)? in
            _creations += 1
            defer { _pendant = nil }
            return _pendant
        }
        await pendant?()
        if case .reponsePerdue = panne { throw URLError(.networkConnectionLost) }
        return reponse
    }
}

@MainActor
@Suite struct AjoutsDeTachesTests {
    private let maintenant = Horodatage("2027-01-13T09:41:00+01:00")!.date
    private let dossier = dossierTemporaire().appendingPathComponent("brouillons")
    private let reseau: ReseauCapricieux
    private let client: ClientAPI

    init() {
        let date = maintenant
        reseau = ReseauCapricieux(maintenant: date)
        client = ClientAPI(base: URL(string: "https://essai.test")!, transport: reseau, coffre: CoffreMemoire(renouvellement: "essai"),
                           cache: Cache(dossier: dossierTemporaire()), maintenant: { date })
    }

    /// Un nouvel objet sur le même dossier : l'app relancée.
    private func ouvrir(compte: Int = 1, cles: Bool = false) -> AjoutsDeTaches {
        let ajouts = AjoutsDeTaches(dossier: dossier)
        ajouts.ouvrir(compte: compte, cles: cles)
        return ajouts
    }

    private func pain(_ jour: String? = "2027-01-14") -> NouvelleTache {
        NouvelleTache(title: "Acheter du pain", space: "perso", due_date: jour.flatMap { Jour($0) })
    }

    private func surLeServeur(_ titre: String = "Acheter du pain") async throws -> [Tache] {
        let (valeurs, erreur) = await lireTout(client.lire("/tasks", ["status": "all"]) as AsyncThrowingStream<Lu<[Tache]>, Error>)
        if let erreur { throw erreur }
        return try #require(valeurs.last).valeur.filter { $0.title == titre }
    }

    @Test func sansReseauElleResteEtPartAuRetourMemeAppRelancee() async throws {
        let ajouts = ouvrir()
        reseau.panne = .coupe
        try ajouts.ajouter(pain())
        let id = try #require(ajouts.entrees.first).tache.id
        #expect(id < 0)
        #expect(await ajouts.envoyer(client) == .horsLigne)
        #expect(ajouts.marque(id) == .enAttente)

        let relancee = ouvrir()
        #expect(relancee.entrees.map(\.tache.title) == ["Acheter du pain"])
        reseau.panne = .aucune
        #expect(await relancee.envoyer(client) == nil)
        #expect(relancee.vide)
        #expect(ouvrir().vide, "plus rien sur l'iPhone")
        let creee = try #require(try await surLeServeur().first)
        #expect(relancee.arrivees.map(\.tache.id) == [creee.id])
        #expect(relancee.numeros[id] == creee.id)
    }

    /// L'écran suit la tâche qu'il vient de recevoir : son numéro d'avant la réponse du serveur donne le vrai après.
    @Test func lesNumerosRendusSontCeuxQueLeServeurTraduit() async throws {
        let ajouts = ouvrir()
        let premier = try ajouts.ajouter(pain())
        let second = try ajouts.ajouter(pain("2027-01-15"))
        #expect(premier < 0 && second < premier, "jamais deux fois le même")
        #expect(ajouts.entrees.map(\.tache.id).contains(second))
        #expect(await ajouts.envoyer(client) == nil)
        let vrai = try #require(ajouts.numeros[second])
        #expect(vrai > 0 && vrai != ajouts.numeros[premier])
        #expect(ajouts.arrivees.map(\.tache.id).contains(vrai))
    }

    @Test func uneReponsePerdueNeRepartQueSiOnLeDemande() async throws {
        let ajouts = ouvrir()
        reseau.panne = .reponsePerdue
        try ajouts.ajouter(pain())
        let id = try #require(ajouts.entrees.first).tache.id
        await ajouts.envoyer(client)
        #expect(ajouts.marque(id) == .aReessayer)
        reseau.panne = .aucune
        await ajouts.envoyer(client)
        let relancee = ouvrir()
        await relancee.envoyer(client)
        #expect(reseau.creations == 1, "ni au retour du réseau, ni au lancement")
        #expect(relancee.bloquees.count == 1)
        relancee.reessayer(id)
        await relancee.envoyer(client)
        #expect(reseau.creations == 2)
        #expect(relancee.vide)
    }

    // MARK: La clé d'envoi (`task_keys`)

    /// Une tâche partie dont la réponse s'est perdue, avec un serveur qui connaît les clés.
    private func reponsePerdue() async throws -> (ajouts: AjoutsDeTaches, id: Int, creee: Tache) {
        let ajouts = ouvrir(cles: true)
        reseau.panne = .reponsePerdue
        try ajouts.ajouter(pain())
        await ajouts.envoyer(client)
        reseau.panne = .aucune
        let id = try #require(ajouts.entrees.first).tache.id
        return (ajouts, id, try #require(try await surLeServeur().first))
    }

    @Test func avecUneCleElleRepartSeuleSansDoublon() async throws {
        let (ajouts, id, creee) = try await reponsePerdue()
        #expect(ajouts.marque(id) == .enAttente)
        let relancee = ouvrir(cles: true)
        #expect(await relancee.envoyer(client) == nil)
        #expect(reseau.creations == 2)
        #expect(try await surLeServeur().map(\.id) == [creee.id], "une seule tâche")
        #expect(relancee.arrivees.map(\.tache.id) == [creee.id])
        #expect(relancee.vide)
    }

    /// Le serveur rend la première version : la correction faite depuis ne doit pas se perdre.
    @Test func corrigeeEntreDeuxEnvoisLaCorrectionPasse() async throws {
        let (ajouts, id, creee) = try await reponsePerdue()
        ajouts.modifier(id) { $0.title = "Acheter du lait" }
        // Un essai qui ne part pas n'efface pas ce que le serveur a peut-être déjà.
        reseau.panne = .coupe
        await ajouts.envoyer(client)
        reseau.panne = .aucune
        #expect(await ajouts.envoyer(client) == nil)
        #expect(try await surLeServeur("Acheter du lait").map(\.id) == [creee.id])
        #expect(try await surLeServeur().isEmpty)
    }

    @Test func modifieeAilleursElleNEstPasDefaite() async throws {
        let (ajouts, _, creee) = try await reponsePerdue()
        let _: Tache = try await client.ecrire(.patch, "/tasks/\(creee.id)", ModifTache(status: .done))
        await ajouts.envoyer(client)
        #expect(try await surLeServeur().map(\.status) == [.done])
    }

    @Test func supprimeeAilleursElleQuitteLaFile() async throws {
        let (ajouts, _, creee) = try await reponsePerdue()
        try await client.supprimer("/tasks/\(creee.id)")
        #expect(await ajouts.envoyer(client) == nil)
        #expect(ajouts.vide)
        #expect(ouvrir().vide)
        #expect(try await surLeServeur().isEmpty)
    }

    /// Partie quand le serveur ignorait les clés : sa mise à jour n'y change rien.
    @Test func partieSansCleElleAttendMemeApresLaMiseAJour() async throws {
        let ajouts = ouvrir(cles: false)
        reseau.panne = .reponsePerdue
        try ajouts.ajouter(pain())
        let id = try #require(ajouts.entrees.first).tache.id
        await ajouts.envoyer(client)
        reseau.panne = .aucune
        ajouts.ouvrir(compte: 1, cles: true)
        await ajouts.envoyer(client)
        #expect(reseau.creations == 1)
        #expect(ajouts.marque(id) == .aReessayer)
    }

    @Test func uneTacheSurLaquelleLeServeurButeNeBloquePasLesSuivantes() async throws {
        let ajouts = ouvrir(cles: true)
        reseau.panne = .bute("Acheter du pain")
        try ajouts.ajouter(pain())
        await ajouts.envoyer(client)
        try ajouts.ajouter(NouvelleTache(title: "Relire le cours", space: "perso", due_date: Jour("2027-01-14")))
        await ajouts.envoyer(client)
        #expect(try await surLeServeur("Relire le cours").count == 1)
        #expect(ajouts.entrees.map(\.tache.title) == ["Acheter du pain"], "elle attend toujours, et repartira")
    }

    /// Créée, mais « sans échéance » ne passe jamais : elle attend son tour derrière les nouvelles.
    @Test func uneMiseAJourToujoursEnEchecNeBloquePasLesNouvelles() async throws {
        let ajouts = ouvrir(cles: true)
        reseau.panne = .modificationsEnPanne
        try ajouts.ajouter(pain(nil))
        await ajouts.envoyer(client)
        #expect(ajouts.numerosCrees.count == 1)
        try ajouts.ajouter(NouvelleTache(title: "Relire le cours", space: "perso", due_date: Jour("2027-01-14")))
        await ajouts.envoyer(client)
        #expect(try await surLeServeur("Relire le cours").count == 1)
        #expect(ajouts.entrees.map(\.tache.title) == ["Acheter du pain"])
        reseau.panne = .aucune
        #expect(await ajouts.envoyer(client) == nil)
        #expect(ajouts.vide)
    }

    /// Le serveur est revenu à une version sans clés : il créerait un doublon. Un essai coupé entre les deux n'y change rien.
    @Test(arguments: [false, true])
    func siLeServeurOublieLesClesElleAttend(_ essaiCoupe: Bool) async throws {
        let (ajouts, id, _) = try await reponsePerdue()
        if essaiCoupe {
            reseau.panne = .coupe
            await ajouts.envoyer(client)
            reseau.panne = .aucune
        }
        ajouts.ouvrir(compte: 1, cles: false)
        await ajouts.envoyer(client)
        #expect(reseau.creations == 1)
        #expect(ajouts.marque(id) == .aReessayer)
        #expect(ouvrir(cles: false).marque(id) == .aReessayer, "l'app relancée non plus")
    }

    @Test func unServeurAncienNeDitRienDesCles() throws {
        func moi(_ fin: String) throws -> Bool? {
            let json = #"{"id":1,"email":"a@b","nom":"A","ecole":null,"lecture_seule":false,"message":null,"modules_coupes":[],"version_min":"1.0""# + fin + "}"
            return try JSONDecoder().decode(Moi.self, from: Data(json.utf8)).task_keys
        }
        #expect(try moi("") == nil)
        #expect(try moi(#","task_keys":true"#) == true)
        #expect(try moi(#","note_keys":true"#) == nil, "l'une ne vaut pas pour l'autre")
    }

    @Test func modifieeEtCocheeSansReseau() async throws {
        let ajouts = ouvrir()
        reseau.panne = .coupe
        try ajouts.ajouter(pain(nil))
        let id = try #require(ajouts.entrees.first).tache.id
        await ajouts.envoyer(client)
        ajouts.modifier(id) {
            $0.title = "Acheter deux pains"
            $0.status = .done
            $0.done = true
        }
        reseau.panne = .aucune
        #expect(await ouvrir().envoyer(client) == nil)
        let creee = try #require(try await surLeServeur("Acheter deux pains").first)
        #expect(creee.status == .done)
        #expect(creee.due_date == nil, "le serveur avait mis aujourd'hui")
    }

    @Test func changeePendantLEnvoiLeDernierTexteGagne() async throws {
        let ajouts = ouvrir()
        try ajouts.ajouter(pain())
        let id = try #require(ajouts.entrees.first).tache.id
        reseau.pendantLaCreation { await MainActor.run { ajouts.modifier(id) { $0.title = "Acheter du lait" } } }
        #expect(await ajouts.envoyer(client) == nil)
        #expect(try await surLeServeur("Acheter du lait").count == 1)
        #expect(try await surLeServeur().isEmpty)
        #expect(ajouts.vide)
    }

    @Test func supprimeePendantLEnvoiElleNeRevientPas() async throws {
        let ajouts = ouvrir()
        try ajouts.ajouter(pain())
        let id = try #require(ajouts.entrees.first).tache.id
        reseau.pendantLaCreation { await MainActor.run { _ = ajouts.supprimer(id) } }
        await ajouts.envoyer(client)
        #expect(reseau.creations == 1)
        #expect(try await surLeServeur().isEmpty)
        #expect(ajouts.arrivees.isEmpty)
    }

    @Test func unRefusAttendUneCorrection() async throws {
        let ajouts = ouvrir()
        reseau.panne = .statut(400)
        try ajouts.ajouter(pain())
        let id = try #require(ajouts.entrees.first).tache.id
        #expect(await ajouts.envoyer(client) == .refus(code: 400, message: "title trop long"))
        #expect(ajouts.marque(id) == .aReessayer)
        ajouts.modifier(id) { $0.title = "Pain" }
        #expect(ajouts.marque(id) == .enAttente)
    }

    @Test func unServeurFermePuisUneErreurInconnue() async throws {
        let ajouts = ouvrir()
        try ajouts.ajouter(pain())
        let id = try #require(ajouts.entrees.first).tache.id
        reseau.panne = .statut(503)
        await ajouts.envoyer(client)
        #expect(ajouts.marque(id) == .enAttente, "la porte était fermée : rien n'a été créé")
        reseau.panne = .statut(502)
        await ajouts.envoyer(client)
        #expect(ajouts.marque(id) == .aReessayer, "la réponse a pu se perdre")
    }

    @Test func jamaisDepuisUnAutreCompteNiApresUneDeconnexion() async throws {
        let ajouts = ouvrir()
        reseau.panne = .coupe
        try ajouts.ajouter(pain())
        await ajouts.envoyer(client)
        reseau.panne = .aucune
        ajouts.ouvrir(compte: 2, cles: false)
        #expect(ajouts.vide)
        await ajouts.envoyer(client)
        #expect(reseau.creations == 0)
        ajouts.ouvrir(compte: 1, cles: false)
        #expect(!ajouts.vide, "une session expirée ne l'a pas effacée")

        try FileManager.default.removeItem(at: dossier)
        ajouts.ouvrir(compte: 1, cles: false)
        #expect(ajouts.vide)
        await ajouts.envoyer(client)
        #expect(reseau.creations == 0)
        #expect(throws: ErreurSurvol.self) { try AjoutsDeTaches(dossier: dossier).ajouter(pain()) }
    }

    /// Session expirée, puis un autre compte se connecte : il ne voit rien avant même que le serveur ait dit qui il est.
    @Test func laSessionFinieNeMontrePlusRien() throws {
        let ajouts = ouvrir()
        try ajouts.ajouter(pain())
        ajouts.fermer()
        #expect(ajouts.vide)
        #expect(throws: ErreurSurvol.self) { try ajouts.ajouter(pain()) }
        ajouts.ouvrir(compte: 1, cles: false)
        #expect(ajouts.entrees.count == 1, "le même compte la retrouve")
    }

    /// Leur dossier est celui des brouillons : un fichier d'une autre forme s'ignore.
    @Test func lesFichiersDesAutresSIgnorent() throws {
        try ouvrir().ajouter(pain())
        try Data(#"{"compte":1,"note":4}"#.utf8).write(to: dossier.appendingPathComponent("note-4.json"))
        #expect(ouvrir().entrees.count == 1)
    }
}
