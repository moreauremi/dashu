import Foundation
import Testing
@testable import SurvolKit

@Suite struct LogiqueTests {
    func j(_ s: String) -> Jour { Jour(s)! }

    func tache(_ id: Int, _ due: String?, _ statut: StatutTache = .todo) -> Tache {
        Tache(id: id, title: "t\(id)", done: statut == .done, status: statut, due_date: due.flatMap(Jour.init), due_time: nil,
              priority: .normal, note: "", items: [], repeat: nil, space: "perso", done_at: nil)
    }

    func evt(_ titre: String, _ debut: String, _ fin: String, entiere: Bool = false, id: Int? = nil) -> Evenement {
        Evenement(title: titre, subject: titre, details: "", location: "", start: Horodatage(debut)!, end: Horodatage(fin)!,
                  all_day: entiere, space: "ecole", event: id)
    }

    // MARK: Sections de tâches

    @Test func sectionsDEcheance() {
        let aujourdhui = j("2026-12-21")
        #expect(section(echeance: j("2026-12-20"), aujourdhui: aujourdhui) == .enRetard)
        #expect(section(echeance: j("2026-12-21"), aujourdhui: aujourdhui) == .aujourdhui)
        #expect(section(echeance: j("2026-12-22"), aujourdhui: aujourdhui) == .demain)
        #expect(section(echeance: j("2026-12-23"), aujourdhui: aujourdhui) == .plusTard)
        #expect(section(echeance: nil, aujourdhui: aujourdhui) == .plusTard)
        #expect(section(echeance: j("2027-01-01"), aujourdhui: j("2026-12-31")) == .demain, "le calcul passe le nouvel an")
    }

    @Test func tachesRangeesParSectionSansLesFaites() {
        let liste = [tache(1, "2026-12-30"), tache(2, "2026-12-01"), tache(3, nil, .doing), tache(4, "2026-12-01", .done), tache(5, "2026-12-22")]
        let g = sections(liste, aujourdhui: j("2026-12-21"))
        #expect(g.map(\.section) == [.enRetard, .demain, .plusTard])
        #expect(g.map { $0.taches.map(\.id) } == [[2], [5], [1, 3]], "l'ordre de l'API est gardé dans chaque section ; la tâche faite n'a pas de section")
        #expect(sections([tache(1, "2026-12-30")], aujourdhui: j("2026-12-21")).map(\.section) == [.plusTard], "pas de section vide")
        #expect(sections([], aujourdhui: j("2026-12-21")).isEmpty)
    }

    // MARK: Jours d'un événement

    @Test func joursCouverts() {
        #expect(evt("a", "2026-12-22T08:00:00+01:00", "2026-12-22T10:00:00+01:00").jours() == [j("2026-12-22")])
        #expect(evt("nuit", "2026-12-22T22:00:00+01:00", "2026-12-23T02:00:00+01:00").jours() == [j("2026-12-22"), j("2026-12-23")])
        // Journée entière : fin exclusive à minuit du lendemain.
        #expect(evt("férié", "2026-12-25T00:00:00+01:00", "2026-12-26T00:00:00+01:00", entiere: true).jours() == [j("2026-12-25")])
        #expect(evt("stage", "2026-12-22T00:00:00+01:00", "2026-12-25T00:00:00+01:00", entiere: true).jours().count == 3)
        // Fin à minuit pile : l'événement ne déborde pas sur le jour suivant.
        #expect(evt("soir", "2026-12-22T20:00:00+01:00", "2026-12-23T00:00:00+01:00").jours() == [j("2026-12-22")])
        #expect(evt("zéro", "2026-12-22T08:00:00+01:00", "2026-12-22T08:00:00+01:00").jours() == [j("2026-12-22")])
    }

    // MARK: Chevauchements (même algorithme que `assign_columns` du site)

    @Test func evenementsSimultanesCoteACote() {
        let liste = [
            evt("A", "2026-11-10T08:00:00+01:00", "2026-11-10T10:00:00+01:00"),
            evt("B", "2026-11-10T09:00:00+01:00", "2026-11-10T11:00:00+01:00"),
            evt("C", "2026-11-10T13:00:00+01:00", "2026-11-10T14:00:00+01:00"),
        ]
        let p = Agenda.journee(j("2026-11-10"), parmi: liste).horaires
        #expect(p.map { [$0.colonnes, $0.colonne] } == [[2, 0], [2, 1], [1, 0]])
        #expect(p.map(\.debut) == [480, 540, 780])
        #expect(p.map(\.fin) == [600, 660, 840])
    }

    @Test func quatorzeHeuresChevaucheQuatorzeHeuresTrente() {
        let p = Agenda.journee(j("2026-11-10"), parmi: [
            evt("long", "2026-11-10T14:00:00+01:00", "2026-11-10T16:00:00+01:00"),
            evt("court", "2026-11-10T14:30:00+01:00", "2026-11-10T15:30:00+01:00"),
        ]).horaires
        #expect(p.map(\.colonnes) == [2, 2])
        #expect(Set(p.map(\.colonne)) == [0, 1])
    }

    @Test func finContreDebutNeChevauchePas() {
        let p = Agenda.journee(j("2026-11-10"), parmi: [
            evt("A", "2026-11-10T08:00:00+01:00", "2026-11-10T10:00:00+01:00"),
            evt("B", "2026-11-10T10:00:00+01:00", "2026-11-10T12:00:00+01:00"),
        ]).horaires
        #expect(p.map(\.colonnes) == [1, 1])
    }

    @Test func troisEnCascadeRetrouventLaPremiereColonneLibre() {
        // A 8-12 ; B 9-10 ; C 10-11 : C reprend la colonne de B ; le paquet a 2 colonnes.
        let p = Agenda.journee(j("2026-11-10"), parmi: [
            evt("A", "2026-11-10T08:00:00+01:00", "2026-11-10T12:00:00+01:00"),
            evt("B", "2026-11-10T09:00:00+01:00", "2026-11-10T10:00:00+01:00"),
            evt("C", "2026-11-10T10:00:00+01:00", "2026-11-10T11:00:00+01:00"),
        ]).horaires
        #expect(p.map(\.colonne) == [0, 1, 1])
        #expect(p.map(\.colonnes) == [2, 2, 2])
    }

    @Test func unJourTresChargeResteLisible() {
        func huit(_ n: Int) -> [EvenementPlace] {
            Agenda.journee(j("2026-11-10"), parmi: (0..<n).map { evt("e\($0)", "2026-11-10T08:00:00+01:00", "2026-11-10T09:00:00+01:00") }).horaires
        }
        #expect(Set(huit(6).map(\.colonne)) == Set(0..<6), "six à la fois : aucun n'est caché")
        #expect(huit(9).allSatisfy { $0.colonnes == 6 && $0.colonne < 6 && $0.largeur == 1 })
    }

    @Test func unEvenementSEtendSurLesColonnesLibres() {
        // Trois à 8 h, puis un seul à 9 h 30 avec le plus long : il prend les deux colonnes libres.
        let p = Agenda.journee(j("2026-11-10"), parmi: [
            evt("long", "2026-11-10T08:00:00+01:00", "2026-11-10T11:00:00+01:00"),
            evt("a", "2026-11-10T08:00:00+01:00", "2026-11-10T09:00:00+01:00"),
            evt("b", "2026-11-10T08:00:00+01:00", "2026-11-10T09:00:00+01:00"),
            evt("seul", "2026-11-10T09:30:00+01:00", "2026-11-10T10:30:00+01:00"),
        ]).horaires
        let seul = p.first { $0.evenement.title == "seul" }
        let long = p.first { $0.evenement.title == "long" }
        #expect(seul?.colonnes == 3 && seul?.colonne == 0 && seul?.largeur == 2)
        #expect(long?.largeur == 1)
        for x in p {
            for y in p where x.evenement.title != y.evenement.title && x.debut < y.fin && y.debut < x.fin {
                #expect(x.colonne + x.largeur <= y.colonne || y.colonne + y.largeur <= x.colonne, "\(x.evenement.title) couvre \(y.evenement.title)")
            }
        }
    }

    @Test func evenementCourtOccupeUnQuartDHeure() {
        let p = Agenda.journee(j("2026-11-10"), parmi: [
            evt("rappel", "2026-11-10T09:00:00+01:00", "2026-11-10T09:00:00+01:00"),
            evt("réunion", "2026-11-10T09:10:00+01:00", "2026-11-10T10:00:00+01:00"),
        ]).horaires
        #expect(p.map(\.colonnes) == [2, 2])
    }

    /// Ce que rend `GET /calendar` pour un devoir Moodle à 23:59 : une minute, donc une fin le lendemain.
    @Test func unDevoirARendreDitUneSeuleHeureEtResteDansLaGrille() {
        let devoir = evt("Rapport", "2026-11-10T23:59:00+01:00", "2026-11-11T00:00:00+01:00")
        #expect(devoir.jours() == [j("2026-11-10")])
        #expect(devoir.heures(le: j("2026-11-10")) == "23:59")
        let journee = Agenda.journee(j("2026-11-10"), parmi: [devoir])
        #expect((journee.horaires[0].debut, journee.horaires[0].fin) == (1425, 1440))
        #expect(journee.plage.upperBound == 24)
    }

    @Test func deuxGroupesALaMemeHeureRestentDeuxCours() {
        let un = evt("Maths", "2026-11-10T08:00:00+01:00", "2026-11-10T10:00:00+01:00")
        var autreSalle = un, autreEspace = un
        autreSalle.location = "B204"
        autreEspace.space = "perso"
        #expect(Agenda.sansDoublon([un, autreSalle, un, autreEspace]) == [un, autreSalle, autreEspace])
    }

    @Test func evenementQuiPasseMinuitEstCoupeAuxBornes() {
        let liste = [evt("nuit", "2026-11-10T22:00:00+01:00", "2026-11-11T02:00:00+01:00")]
        let veille = Agenda.journee(j("2026-11-10"), parmi: liste).horaires
        #expect((veille[0].debut, veille[0].fin) == (1320, 1440))
        let lendemain = Agenda.journee(j("2026-11-11"), parmi: liste).horaires
        #expect((lendemain[0].debut, lendemain[0].fin) == (0, 120))
        #expect(Agenda.journee(j("2026-11-12"), parmi: liste).horaires.isEmpty)
    }

    @Test func journeeEntiereAPart() {
        let liste = [evt("Férié", "2026-12-25T00:00:00+01:00", "2026-12-26T00:00:00+01:00", entiere: true),
                     evt("Cours", "2026-12-25T09:00:00+01:00", "2026-12-25T10:00:00+01:00")]
        let jour = Agenda.journee(j("2026-12-25"), parmi: liste)
        #expect(jour.enTete.map(\.title) == ["Férié"])
        #expect(jour.horaires.map(\.evenement.title) == ["Cours"])
    }

    // MARK: En-tête et heures montrées

    private func jour(_ s: String, _ liste: Evenement...) -> JourneeAgenda { Agenda.journee(j(s), parmi: liste) }

    @Test func heuresDuPremierAuDernierAvecUneHeureDeMarge() {
        #expect(jour("2026-11-10").plage == 8...18, "aucun événement")
        let deux = jour("2026-11-10", evt("a", "2026-11-10T10:15:00+01:00", "2026-11-10T11:00:00+01:00"),
                        evt("b", "2026-11-10T14:00:00+01:00", "2026-11-10T16:00:00+01:00"))
        #expect(deux.plage == 9...17)
        #expect(jour("2026-11-10", evt("a", "2026-11-10T09:00:00+01:00", "2026-11-10T15:01:00+01:00")).plage == 8...17, "arrondi vers le haut")
        #expect(jour("2026-11-10", evt("férié", "2026-11-10T00:00:00+01:00", "2026-11-11T00:00:00+01:00", entiere: true)).plage == 8...18)
    }

    @Test func sixHeuresAuMoinsDansLaJournee() {
        #expect(jour("2026-11-10", evt("court", "2026-11-10T12:00:00+01:00", "2026-11-10T12:30:00+01:00")).plage == 10...16)
        #expect(jour("2026-11-10", evt("tôt", "2026-11-10T00:10:00+01:00", "2026-11-10T01:00:00+01:00")).plage == 0...6)
        #expect(jour("2026-11-10", evt("tard", "2026-11-10T23:55:00+01:00", "2026-11-10T23:59:00+01:00")).plage == 18...24)
        let nuit = evt("nuit", "2026-11-10T22:00:00+01:00", "2026-11-11T02:00:00+01:00")
        #expect(jour("2026-11-10", nuit).plage == 18...24)
        #expect(jour("2026-11-11", nuit).plage == 0...6)
    }

    @Test func septHeuresVontDansLEnTete() {
        let sept = evt("sept", "2026-11-10T09:00:00+01:00", "2026-11-10T16:00:00+01:00")
        let presque = evt("presque", "2026-11-10T09:00:00+01:00", "2026-11-10T15:59:00+01:00")
        let ferie = evt("férié", "2026-11-10T00:00:00+01:00", "2026-11-11T00:00:00+01:00", entiere: true)
        let d = jour("2026-11-10", sept, presque, ferie)
        #expect(d.enTete.map(\.title) == ["férié", "sept"])
        #expect(d.horaires.map(\.evenement.title) == ["presque"])
        // La formation ne compte pas dans la plage.
        let formation = evt("formation", "2026-11-10T09:00:00+01:00", "2026-11-10T17:30:00+01:00")
        #expect(jour("2026-11-10", formation).plage == 8...18)
        #expect(jour("2026-11-10", formation, evt("rdv", "2026-11-10T14:00:00+01:00", "2026-11-10T15:00:00+01:00")).plage == 12...18)
    }

    @Test func plusieursJoursRestentDansLEnTeteAvecLeursHeures() {
        let ecole = evt("école", "2026-11-09T09:00:00+01:00", "2026-11-11T17:00:00+01:00")
        for s in ["2026-11-09", "2026-11-10", "2026-11-11"] {
            #expect(jour(s, ecole).enTete.count == 1)
            #expect(jour(s, ecole).horaires.isEmpty)
        }
        #expect(ecole.heures(le: j("2026-11-09")) == "dès 09:00")
        #expect(ecole.heures(le: j("2026-11-10")) == nil)
        #expect(ecole.heures(le: j("2026-11-11")) == "jusqu’à 17:00")
        #expect(evt("soir", "2026-11-10T14:00:00+01:00", "2026-11-11T00:00:00+01:00").heures(le: j("2026-11-10")) == "14:00 – 00:00")
        #expect(evt("férié", "2026-11-10T00:00:00+01:00", "2026-11-11T00:00:00+01:00", entiere: true).heures(le: j("2026-11-10")) == nil)
    }

    @Test func leChangementDHeureNeChangePasLesSeptHeuresAffichees() {
        // Mars : 01:00 → 08:00 dure 6 heures, mais en occupe 7 dans la grille. Octobre : 01:30 → 07:30, 7 heures pour 6.
        #expect(jour("2026-03-29", evt("mars", "2026-03-29T01:00:00+01:00", "2026-03-29T08:00:00+02:00")).enTete.count == 1)
        let octobre = jour("2026-10-25", evt("octobre", "2026-10-25T01:30:00+02:00", "2026-10-25T07:30:00+01:00"))
        #expect(octobre.enTete.isEmpty)
        #expect(octobre.plage == 0...9)
        // Toute la journée du 29 mars : 23 heures.
        #expect(jour("2026-03-29", evt("stage", "2026-03-28T10:00:00+01:00", "2026-03-30T10:00:00+02:00")).enTete.count == 1)
    }

    // MARK: Changement d'heure

    @Test func nuitDuChangementDHeureDEte() {
        // 29 mars 2026 : 01:30 (+01:00) → 03:30 (+02:00) ne dure qu'une heure.
        let e = evt("astreinte", "2026-03-29T01:30:00+01:00", "2026-03-29T03:30:00+02:00")
        #expect(e.end.instant - e.start.instant == 3600)
        let p = Agenda.journee(j("2026-03-29"), parmi: [e]).horaires
        #expect((p[0].debut, p[0].fin) == (90, 210), "la grille suit l'heure du mur, comme le site")
    }

    @Test func nuitDuChangementDHeureDHiver() {
        let e = evt("astreinte", "2026-10-25T01:30:00+02:00", "2026-10-25T03:30:00+01:00")
        #expect(e.end.instant - e.start.instant == 3 * 3600)
        #expect(e.jours() == [j("2026-10-25")])
    }

    // MARK: Mois, semaine, prochain cours

    @Test func grilleDuMoisFait42JoursDeLundiADimanche() {
        let g = Agenda.grilleDuMois(contenant: j("2027-01-13"))
        #expect(g.count == 42)
        #expect(g.first == j("2026-12-28"), "le 1er janvier 2027 est un vendredi : la grille commence au lundi 28 décembre")
        #expect(g.last == j("2027-02-07"))
        #expect(g.first!.jourDeSemaine == 1)
        #expect(Agenda.grilleDuMois(contenant: j("2026-06-30")).first == j("2026-06-01"), "le 1er juin 2026 est un lundi")
        #expect(g.first!.jours(jusqua: g.last!) < 62)
    }

    @Test func prochainCours() throws {
        let cours = [evt("Maths", "2027-01-13T08:30:00+01:00", "2027-01-13T10:30:00+01:00"),
                     evt("Réseaux", "2027-01-13T10:45:00+01:00", "2027-01-13T12:45:00+01:00"),
                     evt("Dentiste", "2027-01-13T18:15:00+01:00", "2027-01-13T19:00:00+01:00", id: 1),
                     evt("Férié", "2027-01-14T00:00:00+01:00", "2027-01-15T00:00:00+01:00", entiere: true)]
        func a(_ iso: String) -> Date { Horodatage(iso)!.date }
        let avant = try #require(Agenda.prochainCours(parmi: cours, maintenant: a("2027-01-13T08:11:00+01:00")))
        #expect(avant.evenement.title == "Maths")
        #expect(avant.etat == .dans(minutes: 19), "08:30 - 08:11 = 19 minutes")
        #expect(Agenda.prochainCours(parmi: cours, maintenant: a("2027-01-13T08:11:30+01:00"))?.etat == .dans(minutes: 19), "arrondi à la minute supérieure")
        let pendant = try #require(Agenda.prochainCours(parmi: cours, maintenant: a("2027-01-13T09:00:00+01:00")))
        #expect(pendant.evenement.title == "Maths" && pendant.etat == .enCours)
        #expect(Agenda.prochainCours(parmi: cours, maintenant: a("2027-01-13T10:30:00+01:00"))?.evenement.title == "Réseaux", "fin exclusive")
        #expect(Agenda.prochainCours(parmi: cours, maintenant: a("2027-01-13T13:00:00+01:00"))?.evenement.title == "Dentiste", "tout événement compte")
        #expect(Agenda.prochainCours(parmi: cours, maintenant: a("2027-01-13T19:00:00+01:00")) == nil, "pas la journée entière")
        let conges = [evt("Congés", "2027-01-14T00:00:00+01:00", "2027-01-14T23:59:00+01:00"),
                      evt("Congés", "2027-01-18T08:00:00+01:00", "2027-01-22T18:00:00+01:00")]
        #expect(Agenda.prochainCours(parmi: conges, maintenant: a("2027-01-13T19:00:00+01:00")) == nil, "un congé écrit avec des heures non plus")
    }

    // MARK: L'Accueil : des journées variées

    /// Mercredi 13 janvier 2027, sauf dit autrement.
    private func phrase(_ evenements: [Evenement], a iso: String, taches: Int?) -> String? {
        let maintenant = Horodatage(iso)!.date
        return Agenda.phraseDuMoment(Agenda.pointCours(parmi: evenements, maintenant: maintenant), taches: taches, jour: Paris.jour(maintenant))
    }

    @Test func laPhraseDuMoment() {
        let maths = evt("Maths", "2027-01-13T08:30:00+01:00", "2027-01-13T10:30:00+01:00")
        let demain = evt("Réseaux", "2027-01-14T08:30:00+01:00", "2027-01-14T10:30:00+01:00")
        let matin = "2027-01-13T08:00:00+01:00", soir = "2027-01-13T19:00:00+01:00"
        // Le matin : la carte et les tâches parlent d'elles-mêmes.
        #expect(phrase([maths, demain], a: matin, taches: 2) == nil)
        #expect(phrase([maths], a: matin, taches: 0) == "Rien à faire aujourd’hui.")
        #expect(phrase([maths], a: "2027-01-13T09:00:00+01:00", taches: 3) == nil, "pendant le cours")
        // Le soir.
        #expect(phrase([maths, demain], a: soir, taches: 0) == "Ta journée est finie.")
        #expect(phrase([maths], a: soir, taches: 1) == "Plus rien à heure fixe aujourd’hui. Reste 1 tâche.")
        #expect(phrase([maths], a: soir, taches: 12) == "Plus rien à heure fixe aujourd’hui. Reste 12 tâches.")
        // Sans cours, en semaine puis le week-end.
        #expect(phrase([], a: matin, taches: 0) == "Rien de prévu aujourd’hui.")
        #expect(phrase([demain], a: matin, taches: 2) == "Rien à heure fixe aujourd’hui. 2 tâches à faire.")
        #expect(phrase([], a: "2027-01-16T10:00:00+01:00", taches: 0) == "Rien de prévu ce samedi.")
        #expect(phrase([], a: "2027-01-17T10:00:00+01:00", taches: 0) == "Rien de prévu ce dimanche.")
        // Rien n'est affirmé sur des tâches pas encore lues, ni sur un agenda absent.
        #expect(phrase([maths], a: soir, taches: nil) == "Plus rien à heure fixe aujourd’hui.")
        #expect(phrase([], a: matin, taches: nil) == "Rien à heure fixe aujourd’hui.")
        #expect(Agenda.phraseDuMoment(nil, taches: 0, jour: j("2027-01-13")) == "Rien à faire aujourd’hui.")
        #expect(Agenda.phraseDuMoment(nil, taches: 4, jour: j("2027-01-13")) == nil)
        #expect(Agenda.phraseDuMoment(nil, taches: nil, jour: j("2027-01-13")) == nil)
    }

    @Test func uneJourneeEnEntrepriseNEstPasUneJourneeVide() {
        let entreprise = evt("En entreprise", "2027-01-13T00:00:00+01:00", "2027-01-14T00:00:00+01:00", entiere: true)
        let point = Agenda.pointCours(parmi: [entreprise], maintenant: Horodatage("2027-01-13T09:00:00+01:00")!.date)
        #expect(point.touteLaJournee.map(\.title) == ["En entreprise"])
        #expect(point.enCours.isEmpty && point.suivant == nil)
        #expect(phrase([entreprise], a: "2027-01-13T09:00:00+01:00", taches: 0) == "Rien à faire aujourd’hui.")
        #expect(phrase([entreprise], a: "2027-01-13T09:00:00+01:00", taches: 2) == nil)
        #expect(Agenda.pointCours(parmi: [entreprise], maintenant: Horodatage("2027-01-14T00:00:00+01:00")!.date).touteLaJournee.isEmpty, "le lendemain")
    }

    @Test func prochaineEcheanceDansLaSemaine() {
        let vendredi = j("2027-01-15")
        #expect(prochaineEcheance([], apres: vendredi) == nil)
        let liste = [tache(1, "2027-01-15"), tache(2, "2027-01-18"), tache(3, "2027-01-20"), tache(4, "2027-01-16", .done), tache(5, "2027-01-18"), tache(6, nil)]
        let lundi = prochaineEcheance(liste, apres: vendredi)
        #expect(lundi?.jour == j("2027-01-18"), "le week-end se saute, une tâche faite ne compte pas")
        #expect(lundi?.taches.map(\.id) == [2, 5])
        #expect(prochaineEcheance([tache(7, "2027-01-23")], apres: vendredi) == nil, "au-delà d'une semaine")
    }

    @Test func pointCours() {
        let cours = [evt("Maths", "2027-01-13T08:30:00+01:00", "2027-01-13T10:30:00+01:00"),
                     evt("Atelier", "2027-01-13T10:00:00+01:00", "2027-01-13T12:00:00+01:00"),
                     evt("Dentiste", "2027-01-13T18:15:00+01:00", "2027-01-13T19:00:00+01:00", id: 1),
                     evt("Entreprise", "2027-01-14T00:00:00+01:00", "2027-01-15T00:00:00+01:00", entiere: true),
                     evt("Réseaux", "2027-01-15T08:30:00+01:00", "2027-01-15T10:30:00+01:00")]
        func a(_ iso: String) -> Agenda.PointCours { Agenda.pointCours(parmi: cours, maintenant: Horodatage(iso)!.date) }

        let avant = a("2027-01-13T08:00:00+01:00")
        #expect(avant.enCours.isEmpty && avant.suivant?.title == "Maths" && avant.journee == .aVenir)
        let pendant = a("2027-01-13T08:30:00+01:00")
        #expect(pendant.enCours.map(\.title) == ["Maths"] && pendant.suivant?.title == "Atelier", "le début compte")
        let deux = a("2027-01-13T10:15:00+01:00")
        #expect(deux.enCours.map(\.title) == ["Maths", "Atelier"] && deux.suivant?.title == "Dentiste")
        let apres = a("2027-01-13T12:00:00+01:00")
        #expect(apres.enCours.isEmpty && apres.journee == .aVenir, "fin exclusive ; il reste le dentiste")
        #expect(a("2027-01-13T19:00:00+01:00").journee == .finie)
        #expect(a("2027-01-14T09:00:00+01:00").journee == .sansCours, "en entreprise")
        #expect(a("2027-01-15T11:00:00+01:00").suivant == nil)
    }

    @Test func minutesQuiRestent() {
        let fin = Horodatage("2027-01-13T10:30:00+01:00")!
        #expect(Agenda.minutes(de: Horodatage("2027-01-13T10:11:30+01:00")!.date, a: fin) == 19)
        #expect(Agenda.minutes(de: fin.date, a: fin) == 0)
        #expect(Agenda.minutes(de: fin.date.addingTimeInterval(600), a: fin) == 0)
    }

    // MARK: Recherche

    @Test func rechercheSansAccentsNiMajuscules() {
        let mots = Recherche.mots(" Réseau, VLAN! ")
        #expect(mots == ["Réseau", "VLAN"])
        #expect(Recherche.correspond(mots, ["Cours reseau", "trunk et vlan"]), "chaque mot dans un champ ou l'autre")
        #expect(!Recherche.correspond(mots, ["Cours réseau"]))
        #expect(Recherche.mots("!? ").isEmpty)
    }

    @Test func leServeurCompleteSansDeplacerCeQuiEstLa() {
        func espace(_ slug: String, _ nom: String) -> Espace {
            Espace(slug: slug, name: nom, color: "teal", icon: "home", archived: false, mine: true, auto_mp4: false, auto_heic_jpeg: false)
        }
        let ici = [espace("b", "ici"), espace("a", "ici")]
        let tout = Recherche.completer(ici, avec: [espace("a", "serveur"), espace("c", "serveur")])
        #expect(tout.map(\.slug) == ["b", "a", "c"])
        #expect(tout[1].name == "ici")
    }
}
