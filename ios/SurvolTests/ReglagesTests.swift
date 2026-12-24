import SurvolKit
import Foundation
import SurvolKit
import SwiftUI
import Testing

@testable import Survol

/// Sur le thread principal : `PastilleCompte`, `EcranCouleur` et `EcranSuppression` sont des vues.
@MainActor
struct ReglagesTests {
    // MARK: La barre du bas

    @Test func laBarreOublieLesModulesCoupes() {
        #expect(RaccourcisBarre.visibles(["tasks", "notes", "calendar"], coupes: ["notes"]) == ["tasks", "calendar"])
    }

    @Test func uneListeSansEcranConnuRevientAuxOngletsParDefaut() {
        #expect(RaccourcisBarre.visibles(["search", "new-note"], coupes: []) == Barre.parDefaut)
        #expect(RaccourcisBarre.visibles(["notes"], coupes: ["notes"]) == ["dashboard", "tasks", "calendar"])
    }

    @Test func lesActionsDuSiteSontGardeesTantQuIlResteDeLaPlace() {
        let anciennes = ["dashboard", "search", "settings"]
        #expect(RaccourcisBarre.aEnregistrer(choisis: ["notes", "tasks"], anciennes: anciennes) == ["notes", "tasks", "search", "settings"])
        #expect(RaccourcisBarre.aEnregistrer(choisis: ["notes", "tasks", "files"], anciennes: anciennes) == ["notes", "tasks", "files", "search"])
        #expect(RaccourcisBarre.aEnregistrer(choisis: ["tasks", "notes", "files", "calendar"], anciennes: anciennes).count == Barre.maximum)
    }

    @Test func plusOuvreLesEcransQuiNeSontPasDansLaBarre() {
        let barre = Barre(cles: ["tasks", "notes"])
        let eteints = ["revisions", "minuteur", "messages", "tableaux"]
        #expect(RaccourcisBarre.horsBarre(barre.onglets, coupes: eteints) == [.accueil, .fichiers, .agenda])
        #expect(RaccourcisBarre.horsBarre(barre.onglets, coupes: eteints + ["files"]) == [.accueil, .agenda])
        #expect(RaccourcisBarre.horsBarre(barre.onglets, coupes: ["revisions", "tableaux"]) == [.accueil, .fichiers, .agenda, .messages, .minuteur])
    }

    @Test func glisserUnCranSansSortirDeLaListe() {
        let liste = ["tasks", "notes", "files"]
        #expect(RaccourcisBarre.decaler(liste, "notes", pas: -1) == ["notes", "tasks", "files"])
        #expect(RaccourcisBarre.decaler(liste, "notes", pas: 1) == ["tasks", "files", "notes"])
        #expect(RaccourcisBarre.decaler(liste, "tasks", pas: -1) == liste)
        #expect(RaccourcisBarre.decaler(liste, "files", pas: 1) == liste)
        #expect(RaccourcisBarre.decaler(liste, "inconnu", pas: 1) == liste)
    }

    @Test(arguments: Onglet.allCases.filter { $0 != .plus })
    func chaqueOngletRetrouveSaCle(_ onglet: Onglet) {
        #expect(onglet.cle.flatMap(Onglet.init(cle:)) == onglet)
        #expect(RaccourcisBarre.ecrans.contains(onglet.cle ?? ""))
    }

    // MARK: Ce qui part au serveur

    @Test func seulsLesChampsChangesPartent() throws {
        func json(_ corps: some Encodable) throws -> String {
            String(decoding: try JSONEncoder().encode(corps), as: UTF8.self)
        }
        #expect(try json(CorpsReglages(theme: "dark")) == #"{"theme":"dark"}"#)
        #expect(try json(CorpsReglages(mobile_tabs: ["tasks", "notes"])) == #"{"mobile_tabs":["tasks","notes"]}"#)
        #expect(try json(CorpsSuppression(compte: 1)) == #"{"compte":1}"#)
    }

    // MARK: Les phrases

    /// Un serveur plus ancien que l'app : l'écran manque, rien n'a été supprimé.
    @Test func unePartieAbsenteDuServeurNEstPasUnElementDisparu() {
        let inconnue = ErreurSurvol.refus(code: 404, message: "route d'API inconnue")
        #expect(inconnue.phrase == ErreurSurvol.phraseRouteInconnue)
        #expect(RefusCompte(code: 404, message: "route d'API inconnue").phrase == ErreurSurvol.phraseRouteInconnue)
        #expect(ErreurSurvol.refus(code: 404, message: "note introuvable").phrase == "Cet élément n’existe plus, ou tu n’y as plus accès.")
    }

    // MARK: Apparence, compte, adresses

    @Test func leThemeSuitLIPhoneParDefaut() {
        #expect(Apparence.system.schema == nil)
        #expect(Apparence(rawValue: "dark")?.schema == .dark)
        #expect(Apparence(rawValue: "light")?.schema == .light)
        #expect(Apparence(rawValue: "autre") == nil)
    }

    @Test func linitialeDuCompte() {
        #expect(PastilleCompte.initiale("élodie Martin") == "É")
        #expect(PastilleCompte.initiale("  Lina") == "L")
        #expect(PastilleCompte.initiale("") == nil)
        #expect(PastilleCompte.initiale("123") == nil)
    }

    @Test func lesPagesDuSiteSontCellesDuServeur() throws {
        let serveur = try #require(URL(string: "https://app.survol.dev"))
        #expect(PagesDuSite.url("/cgu", serveur: serveur).absoluteString == "https://app.survol.dev/cgu")
        #expect(PagesDuSite.url("/settings/compte#appareils", serveur: serveur).absoluteString == "https://app.survol.dev/settings/compte#appareils")
    }

    @Test func lesCouleursDEspaceOntLeurNom() {
        #expect(EcranCouleur.nom("teal") == "Bleu-vert")
        #expect(EcranCouleur.choix.count == 6)
    }

    // MARK: Supprimer le compte

    @Test func unMotDePasseSeSaisitSeulementQuandLeCompteEnA() {
        #expect(!EcranSuppression.pret(exige: true, saisie: ""))
        #expect(EcranSuppression.pret(exige: true, saisie: "x"))
        #expect(EcranSuppression.pret(exige: false, saisie: ""))
        #expect(!EcranSuppression.pret(exige: nil, saisie: "x"), "on ne sait pas encore ce que le compte demande")
    }
}

struct OctetsTests {
    @Test func zeroSEcritEnChiffres() {
        #expect(0.enOctets.first == "0")
        #expect(1_800_000.enOctets.contains("Mo") || 1_800_000.enOctets.contains("MB"))
    }
}
