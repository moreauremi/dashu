import Foundation
import SurvolKit
import Testing

@testable import Survol

struct AgendaTests {
    private func h(_ texte: String) throws -> Heure { try #require(Heure(texte)) }

    @Test func changerLeDebutGardeLaDuree() throws {
        var creneau = Creneau(debut: try h("09:00"), fin: try h("10:30"))
        creneau.debut = try h("14:00")
        #expect(creneau.fin == (try h("15:30")))
        #expect(creneau.valable)
    }

    @Test func laFinResteDansLaJournee() throws {
        var creneau = Creneau(debut: try h("09:00"), fin: try h("11:00"))
        creneau.debut = try h("23:00")
        #expect(creneau.fin == (try h("23:59")))
    }

    @Test func uneHeureDepuisLEndroitTouche() throws {
        #expect(Creneau.dUneHeure(depuis: try h("14:30")).fin == (try h("15:30")))
        #expect(Creneau.dUneHeure(depuis: try h("23:00")).fin == (try h("23:59")))
        #expect(Creneau.dUneHeure(depuis: try h("23:00")).valable)
    }

    @Test(arguments: [
        ("10:00", 607, "10:00"), ("10:00", 608, "10:15"), ("10:00", 622, "10:15"), ("10:00", 623, "10:30"), ("10:00", 592, "09:45"),
        // Hors d'un quart d'heure : sa place d'abord, puis les quarts ronds.
        ("10:10", 612, "10:10"), ("10:10", 620, "10:15"),
        // Les bornes de la journée : une heure et demie finit à 23:59 au plus.
        ("10:00", -40, "00:00"), ("10:00", 2000, "22:15"),
    ])
    func poseAuQuartDHeure(depart: String, minute: Int, attendu: String) throws {
        let debut = try h(depart)
        let creneau = Creneau(debut: debut, fin: try #require(Heure(heure: debut.heure + 1, minute: debut.minute + 30)))
        let pose = creneau.pose(a: minute)
        #expect(pose.debut == (try h(attendu)))
        #expect(pose.duree == 90)
    }

    @Test func unQuartDHeurePlusTardResteDansLaJournee() throws {
        let creneau = Creneau(debut: try h("22:30"), fin: try h("23:44"))
        #expect(creneau.decale(de: 15)?.fin == (try h("23:59")))
        #expect(creneau.decale(de: 15)?.decale(de: 15) == nil)
        #expect(Creneau(debut: try h("00:10"), fin: try h("01:00")).decale(de: -15) == nil)
    }

    @Test func uneDureeEnUnToucher() throws {
        let creneau = Creneau(debut: try h("14:00"), fin: try h("15:00"))
        #expect(creneau.durant(90) == Creneau(debut: try h("14:00"), fin: try h("15:30")))
        #expect(Creneau(debut: try h("23:00"), fin: try h("23:59")).durant(60) == nil, "la fin passerait minuit")
    }

    @Test func lHeureQuiNExistePasEnMars() throws {
        let passage = try #require(Jour("2027-03-28"))
        let creneau = Creneau(debut: try h("02:15"), fin: try h("03:15"))
        #expect(!creneau.existe(le: passage))
        #expect(creneau.existe(le: passage.ajouter(jours: 1)))
        #expect(Creneau(debut: try h("01:00"), fin: try h("03:00")).existe(le: passage))
    }

    @Test func seulUnEvenementASoiSurUnJourSeDeplace() throws {
        func evenement(_ debut: String, _ fin: String, entiere: Bool = false, id: Int? = 1) throws -> Evenement {
            try JSONDecoder().decode(Evenement.self, from: Data("""
            {"title": "Oral", "subject": "Oral", "details": "", "location": "", "start": "\(debut)", "end": "\(fin)",
             "all_day": \(entiere), "space": "perso", "event": \(id.map(String.init) ?? "null")}
            """.utf8))
        }
        #expect(try evenement("2027-01-11T10:00:00+01:00", "2027-01-11T11:00:00+01:00").creneauDeplacable != nil)
        #expect(try evenement("2027-01-11T10:00:00+01:00", "2027-01-11T11:00:00+01:00", id: nil).creneauDeplacable == nil, "un cours importé")
        #expect(try evenement("2027-01-11T00:00:00+01:00", "2027-01-12T00:00:00+01:00", entiere: true).creneauDeplacable == nil)
        #expect(try evenement("2027-01-11T23:00:00+01:00", "2027-01-12T00:00:00+01:00").creneauDeplacable == nil, "l'API ne sait pas finir à minuit")
    }

    /// Pincer : la hauteur reste entre 40 et 96 points, et l'heure sous les doigts ne bouge pas.
    @Test(arguments: [(0.75, 48.0), (0.1, 40.0), (1.25, 80.0), (9.0, 96.0)])
    func pincerGardeLHeureSousLesDoigts(ampleur: Double, attendue: Double) {
        let marge = 12.0
        let pince = Pincement(depart: 64, doigts: 300, defile: 400, ampleur: ampleur)
        #expect(pince.densite == attendue)
        let avant = (400 + 300 - marge) / 64
        let apres = (pince.defilement(marge: marge) + 300 - marge) / pince.densite
        #expect(abs(avant - apres) < 0.001)
    }

    @Test func pincerEnHautNeRemontePasPlusHaut() {
        #expect(Pincement(depart: 64, doigts: 300, defile: 0, ampleur: 0.5).defilement(marge: 12) == 0)
    }

    @Test func creneauPropose() throws {
        let maintenant = try #require(Horodatage("2027-01-11T09:41:00+01:00"))
        #expect(Creneau.propose(pour: maintenant.jour, maintenant: maintenant).debut == (try h("10:00")))
        #expect(Creneau.propose(pour: maintenant.jour.ajouter(jours: 1), maintenant: maintenant).debut == (try h("09:00")))
        let tard = try #require(Horodatage("2027-01-11T23:30:00+01:00"))
        #expect(Creneau.propose(pour: tard.jour, maintenant: tard).debut == (try h("22:00")))
    }

    /// Créé, déplacé puis supprimé : l'écran suit chaque réponse, sans attendre la relecture du mois.
    @Test @MainActor func unEvenementSeDeplaceSansChangerDIdentite() async throws {
        let session = Session(
            serveur: URL(string: "https://essai.invalid")!,
            transport: TransportEssai(),
            coffre: CoffreMemoire(renouvellement: "essai"),
            cache: Cache(dossier: URL.temporaryDirectory.appending(path: "agenda-\(UUID().uuidString)"))
        )
        let espaces = EspaceActif(session: session)
        await espaces.charger()
        let modele = ModeleAgenda(session: session, espaces: espaces)
        let jour = modele.jour
        await modele.charger(modele.mois)
        func trouve() -> Evenement? { modele.journee(jour).horaires.map(\.evenement).first { $0.title == "Oral blanc" } }

        let corps = CorpsEvenement(title: "Oral blanc", date: jour, start: Heure("10:00"), end: Heure("11:00"), space: "perso")
        #expect(await modele.enregistrer(corps, id: nil) == nil)
        let cree = try #require(trouve())
        #expect(modele.enregistres == 1)

        #expect(await modele.enregistrer(CorpsEvenement(start: Heure("14:00"), end: Heure("15:00")), id: cree.event) == nil)
        let deplace = try #require(trouve())
        #expect(deplace.start.heure == Heure("14:00"))
        #expect(deplace.id == cree.id, "le bloc glisse, il n'est pas remplacé")

        modele.supprimer(try #require(cree.event))
        #expect(trouve() == nil, "il part tout de suite")
    }

    @Test @MainActor func deplacerPuisAnnuler() async throws {
        let (modele, _, _) = try await agenda()
        let oral = try await oralBlanc(modele)
        modele.deplacer(oral, a: Creneau(debut: try h("14:15"), fin: try h("15:15")))
        #expect(debut(modele) == (try h("14:15")), "l'écran suit sans attendre")
        // Un second geste pendant l'envoi du premier : il part de l'heure montrée.
        modele.deplacer(try #require(trouver(modele)), a: Creneau(debut: try h("14:30"), fin: try h("15:30")))
        await modele.dernierDeplacement?.value
        #expect(debut(modele) == (try h("14:30")))
        let action = try #require(modele.avis?.action)
        #expect(action.titre == "Annuler")
        action.faire()
        await modele.dernierDeplacement?.value
        #expect(debut(modele) == (try h("14:15")))
        #expect(modele.avis?.action == nil)
    }

    @Test @MainActor func changeAilleursPendantCeTemps() async throws {
        let (modele, session, _) = try await agenda()
        let oral = try await oralBlanc(modele)
        let _: EvenementPerso = try await session.client.ecrire(
            .patch, "/events/\(try #require(oral.event))", CorpsEvenement(start: try h("08:00"), end: try h("09:00"))
        )
        modele.deplacer(oral, a: Creneau(debut: try h("14:00"), fin: try h("15:00")))
        await modele.dernierDeplacement?.value
        #expect(debut(modele) == (try h("08:00")), "l'autre changement n'est pas écrasé")
        #expect(modele.avis?.sorte == .echec)
        #expect(modele.avis?.action == nil)
    }

    @Test @MainActor func sansReseauIlRevientASaPlace() async throws {
        let (modele, _, transport) = try await agenda()
        let oral = try await oralBlanc(modele)
        transport.coupe = true
        modele.deplacer(oral, a: Creneau(debut: try h("14:00"), fin: try h("15:00")))
        await modele.dernierDeplacement?.value
        #expect(debut(modele) == (try h("10:00")))
        transport.coupe = false
        try #require(modele.avis?.action).faire()
        await modele.dernierDeplacement?.value
        #expect(debut(modele) == (try h("14:00")), "« Réessayer » refait le même geste")
    }

    /// Tirer pour actualiser pendant l'envoi : le serveur a encore l'ancienne heure, l'écran garde la nouvelle.
    @Test @MainActor func uneRelecturePendantLeDeplacementNeLeDefaitPas() async throws {
        let (modele, _, transport) = try await agenda()
        let oral = try await oralBlanc(modele)
        transport.retenue = "PATCH /events/\(try #require(oral.event))"
        modele.deplacer(oral, a: Creneau(debut: try h("14:00"), fin: try h("15:00")))
        await modele.charger(modele.mois)
        #expect(debut(modele) == (try h("14:00")))
        transport.retenue = nil
        await modele.dernierDeplacement?.value
        await modele.charger(modele.mois)
        #expect(debut(modele) == (try h("14:00")), "la relecture d'après passe")
    }

    /// 10:00 → 14:00 → 15:00, la réponse du premier perdue : le second part de 14:00, sans accuser personne.
    @Test @MainActor func uneReponsePerdueNEstPasUnConflit() async throws {
        let (modele, _, transport) = try await agenda()
        let oral = try await oralBlanc(modele)
        transport.perdue = "PATCH /events/\(try #require(oral.event))"
        modele.deplacer(oral, a: Creneau(debut: try h("14:00"), fin: try h("15:00")))
        modele.deplacer(try #require(trouver(modele)), a: Creneau(debut: try h("15:00"), fin: try h("16:00")))
        await modele.dernierDeplacement?.value
        #expect(transport.perdue == nil)
        #expect(debut(modele) == (try h("15:00")))
        #expect(modele.avis?.sorte == .fait)
        try #require(modele.avis?.action).faire()
        await modele.dernierDeplacement?.value
        #expect(debut(modele) == (try h("14:00")), "« Annuler » ne défait que le dernier geste")
    }

    @MainActor private func agenda() async throws -> (ModeleAgenda, Session, TransportCoupable) {
        let transport = TransportCoupable()
        let session = Session(
            serveur: try #require(URL(string: "https://essai.invalid")), transport: transport, coffre: CoffreMemoire(renouvellement: "essai"),
            cache: Cache(dossier: URL.temporaryDirectory.appending(path: "agenda-\(UUID().uuidString)"))
        )
        let espaces = EspaceActif(session: session)
        await espaces.charger()
        let modele = ModeleAgenda(session: session, espaces: espaces)
        await modele.charger(modele.mois)
        return (modele, session, transport)
    }

    /// Un événement à soi, aujourd'hui de 10:00 à 11:00.
    @MainActor private func oralBlanc(_ modele: ModeleAgenda) async throws -> Evenement {
        let corps = CorpsEvenement(title: "Oral blanc", date: modele.jour, start: try h("10:00"), end: try h("11:00"), space: "perso")
        #expect(await modele.enregistrer(corps, id: nil) == nil)
        return try #require(trouver(modele))
    }

    @MainActor private func trouver(_ modele: ModeleAgenda) -> Evenement? {
        modele.journee(modele.jour).horaires.map(\.evenement).first { $0.title == "Oral blanc" }
    }

    @MainActor private func debut(_ modele: ModeleAgenda) -> Heure? { trouver(modele)?.start.heure }

    /// Une semaine : sept jours qui se suivent, lundi d'abord, même quand elle change d'année ou d'heure.
    @Test(arguments: [
        ("2027-01-01", "2026-12-28", "2027-01-03", "28 déc. – 3 janv."),
        ("2027-03-28", "2027-03-22", "2027-03-28", "22 – 28 mars"),
        ("2027-10-31", "2027-10-25", "2027-10-31", "25 – 31 octobre"),
        ("2028-02-29", "2028-02-28", "2028-03-05", "28 févr. – 5 mars"),
    ])
    func bornesDeLaSemaine(jour: String, lundi: String, dimanche: String, ecrites: String) throws {
        let jour = try #require(Jour(jour))
        let semaine = jour.saSemaine
        #expect(semaine.count == 7)
        #expect(semaine.first == Jour(lundi))
        #expect(semaine.last == Jour(dimanche))
        #expect(semaine.contains(jour))
        #expect(jour.bornesDeLaSemaine == ecrites)
    }

    @Test func moisSuivantEtPrecedent() throws {
        let janvier = try #require(Jour("2027-01-31"))
        #expect(janvier.premierDuMois == Jour("2027-01-01"))
        #expect(janvier.decale(mois: 1) == Jour("2027-02-01"))
        #expect(janvier.decale(mois: -1) == Jour("2026-12-01"))
        #expect(janvier.decale(mois: 12) == Jour("2028-01-01"))
    }
}
