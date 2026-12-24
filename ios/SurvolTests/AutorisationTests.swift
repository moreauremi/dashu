import Foundation
import SurvolKit
import Testing
import UserNotifications

@testable import Survol

/// La question des notifications au premier lancement connecté.
struct AutorisationTests {
    private let reglages: UserDefaults

    init() throws {
        reglages = try #require(UserDefaults(suiteName: "essai-\(UUID().uuidString)"))
    }

    /// Le nombre de questions posées pour `fois` lancements.
    private func lancer(_ etat: UNAuthorizationStatus, reponse: Bool, fois: Int = 1) async -> Int {
        var questions = 0
        for _ in 0..<fois {
            await Autorisation.demanderAuDebut(reglages: reglages, etat: { etat }, question: { questions += 1; return reponse })
        }
        return questions
    }

    private var choisis: (cours: Int, taches: Bool) {
        (reglages.integer(forKey: ReglagesRappels.Cle.cours), reglages.bool(forKey: ReglagesRappels.Cle.taches))
    }

    @Test func accepteAllumeLesRappelsEtNeSeDemandeQuUneFois() async {
        #expect(await lancer(.notDetermined, reponse: true, fois: 3) == 1)
        #expect(choisis == (15, true))
        // Masquer le contenu reste l'habitude.
        #expect(reglages.object(forKey: ReglagesRappels.Cle.discret) == nil)
    }

    @Test func refuseNeChangeRienEtNeRedemandePas() async {
        #expect(await lancer(.notDetermined, reponse: false, fois: 3) == 1)
        #expect(choisis == (0, false))
        #expect(await lancer(.denied, reponse: true) == 0)
    }

    @Test func dejaAutoriseAllumeSansQuestion() async {
        #expect(await lancer(.authorized, reponse: false) == 0)
        #expect(choisis == (15, true))
    }

    @Test func unChoixDejaFaitReste() async {
        reglages.set(0, forKey: ReglagesRappels.Cle.cours)
        #expect(await lancer(.authorized, reponse: false) == 0)
        #expect(choisis == (0, false))
    }

    /// Exigence 25 : rien de lisible sur l'écran verrouillé, sauf si on l'a voulu.
    @Test func leTitreNEstNeutreQueSiLIPhoneMontreToujoursLesApercus() async {
        await MainActor.run {
            #expect(!Systeme.neutre(discret: true, apercus: .whenAuthenticated))
            #expect(!Systeme.neutre(discret: true, apercus: .never))
            #expect(Systeme.neutre(discret: true, apercus: .always))
            #expect(!Systeme.neutre(discret: false, apercus: .always))
        }
    }
}
