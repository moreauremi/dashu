import Foundation
import SurvolKit
import UserNotifications

/// La permission des notifications. Hors du fil principal : les objets du système n'en sortent pas.
enum Autorisation {
    /// Une fois par installation, dès que l'app est connectée : la question d'iOS, sans écran à nous avant.
    /// Acceptée, les rappels s'allument. Refusée, rien ne change et l'app ne redemande jamais seule.
    static func demanderAuDebut(
        reglages: UserDefaults = .standard,
        etat: () async -> UNAuthorizationStatus = Autorisation.etat,
        question: () async -> Bool = Autorisation.poserLaQuestion
    ) async {
        guard !reglages.bool(forKey: ReglagesRappels.Cle.demandee) else { return }
        let permis: Bool
        switch await etat() {
        case .notDetermined: permis = await question()
        case .denied: permis = false
        default: permis = true
        }
        // Noté après la réponse : l'app fermée pendant la question la reposera.
        reglages.set(true, forKey: ReglagesRappels.Cle.demandee)
        if permis { allumer(reglages) }
    }

    /// Les réglages par défaut, seulement si personne n'a rien choisi : « Jamais » est un choix.
    static func allumer(_ reglages: UserDefaults) {
        guard reglages.object(forKey: ReglagesRappels.Cle.cours) == nil,
              reglages.object(forKey: ReglagesRappels.Cle.taches) == nil
        else { return }
        reglages.set(15, forKey: ReglagesRappels.Cle.cours)
        reglages.set(true, forKey: ReglagesRappels.Cle.taches)
    }

    /// Refusée puis rallumée dans les réglages de l'iPhone.
    static func allumerSiPermis() async {
        if await etat() == .authorized { allumer(.standard) }
    }

    /// iOS n'affiche sa question qu'une fois ; ensuite il rend la réponse déjà donnée. Vrai si c'est non.
    static func demander() async -> Bool {
        _ = await poserLaQuestion()
        return await refusee()
    }

    static func refusee() async -> Bool { await etat() == .denied }

    static func etat() async -> UNAuthorizationStatus {
        await UNUserNotificationCenter.current().notificationSettings().authorizationStatus
    }

    /// « Afficher les aperçus », dans les réglages de l'iPhone. Relu à chaque programmation, donc à chaque retour dans l'app.
    static func apercus() async -> UNShowPreviewsSetting {
        await UNUserNotificationCenter.current().notificationSettings().showPreviewsSetting
    }

    static func poserLaQuestion() async -> Bool {
        (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])) ?? false
    }
}
