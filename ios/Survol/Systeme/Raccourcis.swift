import AppIntents
import Foundation
import SurvolKit

/// « Ajoute une tâche dans Survol » : Siri demande le titre, la tâche part dans Perso pour aujourd'hui, comme l'ajout rapide.
struct AjouterUneTache: AppIntent {
    static let title: LocalizedStringResource = "Ajouter une tâche"
    static let supportedModes: IntentModes = .background
    /// iPhone verrouillé : personne n'écrit dans le compte sans l'avoir déverrouillé.
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresLocalDeviceAuthentication

    @Parameter(title: "Titre", requestValueDialog: "Quelle tâche ?")
    var titre: String

    static var parameterSummary: some ParameterSummary {
        Summary("Ajouter la tâche \(\.$titre)")
    }

    @MainActor
    func perform() async throws -> some IntentResult & ProvidesDialog {
        let titre = self.titre.trimmingCharacters(in: .whitespacesAndNewlines)
        let espace = EspaceActif.ensemble
        let creee: Tache = try await RefusSiri.traduire { client in
            try await client.ecrire(.post, "/tasks", NouvelleTache(title: titre, space: espace))
        }
        // Si l'app est ouverte, ses écrans montrent la tâche ; fermée, les rappels suivent quand même.
        await Session.partagee.reveiller()
        await Systeme.actualiser(Session.partagee)
        return .result(dialog: "« \(creee.title) » est dans tes tâches d’aujourd’hui.")
    }
}

/// « Qu’est-ce que j’ai ensuite dans Survol ? »
struct DireLeProchainCours: AppIntent {
    static let title: LocalizedStringResource = "Ensuite"
    static let supportedModes: IntentModes = .background
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresLocalDeviceAuthentication

    @MainActor
    func perform() async throws -> some IntentResult & ProvidesDialog {
        let phrase = try await RefusSiri.traduire { try await $0.phraseDuProchainCours() }
        return .result(dialog: "\(phrase)")
    }
}

/// Un refus que Siri lit à voix haute.
struct RefusSiri: Error, CustomLocalizedStringResourceConvertible {
    let phrase: String
    var localizedStringResource: LocalizedStringResource { "\(phrase)" }

    @MainActor
    static func traduire<T: Sendable>(_ appel: @Sendable (ClientAPI) async throws -> T) async throws -> T {
        let session = Session.partagee
        let connexion = RefusSiri(phrase: "Ouvre Survol et connecte-toi d’abord.")
        // Lancée avant le premier déverrouillage, l'app n'a pas pu lire le trousseau : ce n'est pas une déconnexion.
        session.relire()
        switch session.etat {
        case .connectee: break
        case .deconnectee: throw connexion
        case .illisible: throw RefusSiri(phrase: "Déverrouille ton iPhone, puis réessaie.")
        }
        do {
            return try await appel(session.client)
        } catch let erreur as ErreurSurvol {
            session.noter(erreur)
            if session.etat == .deconnectee { Systeme.effacer() }
            throw erreur == .deconnecte ? connexion : RefusSiri(phrase: erreur.phrase)
        }
    }
}

struct RaccourcisSurvol: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: AjouterUneTache(),
            phrases: [
                "Ajoute une tâche dans \(.applicationName)",
                "Nouvelle tâche dans \(.applicationName)",
            ],
            shortTitle: "Ajouter une tâche",
            systemImageName: "checklist"
        )
        AppShortcut(
            intent: DireLeProchainCours(),
            phrases: [
                "Qu’est-ce que j’ai ensuite dans \(.applicationName)",
                "Mon programme dans \(.applicationName)",
                "Quel est mon prochain cours dans \(.applicationName)",
                "Mon prochain cours dans \(.applicationName)",
            ],
            shortTitle: "Ensuite",
            systemImageName: "calendar"
        )
    }
}
