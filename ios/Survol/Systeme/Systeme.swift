import SurvolKit
import SwiftUI
import UserNotifications
import WidgetKit

/// Ce que l'app pose dans l'iPhone, hors de ses écrans : les rappels et l'extrait du widget. Posé d'un bloc, effacé d'un bloc.
@MainActor
enum Systeme {
    /// Relit l'agenda et les tâches, puis remplace tout. Sans réseau ni copie, ce qui est déjà posé reste.
    static func actualiser(_ session: Session) async {
        let maintenant = Date()
        do {
            let agenda = try await session.client.agendaProche(depuis: Paris.jour(maintenant))
            let lues: Lu<[Tache]> = try await session.client.derniere("/tasks", ["status": "all"])
            let espaces = try await session.client.espacesVisibles()
            // Déconnecté pendant la lecture : on ne repose rien. Aucune attente entre ce contrôle et la pose.
            guard !Task.isCancelled, session.etat == .connectee else { return }
            let visibles = Set(espaces.map(\.slug))
            let evenements = agenda.evenements.filter { visibles.contains($0.space) }
            let taches = lues.valeur.filter { visibles.contains($0.space) }
            poser(Rappels.programme(evenements: evenements, taches: taches, reglages: .actuels, maintenant: maintenant))
            laisserAuWidget(ExtraitWidget(
                evenements: evenements,
                taches: taches,
                couleurs: Dictionary(espaces.map { ($0.slug, $0.color) }, uniquingKeysWith: { premier, _ in premier }),
                discret: ReglagesRappels.actuels.discret,
                debut: Paris.jour(maintenant)
            ))
        } catch {
            session.noter(error)
        }
    }

    /// À la déconnexion : plus rien du compte hors de l'app.
    static func effacer() {
        Demandes.partagees.action = nil
        let centre = UNUserNotificationCenter.current()
        centre.removeAllPendingNotificationRequests()
        centre.removeAllDeliveredNotifications()
        if let dossier = GroupeApps.dossier {
            ExtraitWidget.effacer(dossier: dossier)
            WidgetCenter.shared.reloadAllTimelines()
        }
    }

    private static func laisserAuWidget(_ extrait: ExtraitWidget) {
        guard let dossier = GroupeApps.dossier, (try? extrait.ecrire(dossier: dossier)) == true else { return }
        WidgetCenter.shared.reloadAllTimelines()
    }

    private static func poser(_ rappels: [Rappel]) {
        let centre = UNUserNotificationCenter.current()
        centre.removeAllPendingNotificationRequests()
        // Un instant précis, en temps universel : ni le voyage ni le changement d'heure ne le déplacent.
        var calendrier = Calendar(identifier: .gregorian)
        calendrier.timeZone = .gmt
        for rappel in rappels {
            let contenu = UNMutableNotificationContent()
            contenu.title = rappel.titre
            contenu.body = rappel.texte
            contenu.sound = .default
            contenu.threadIdentifier = rappel.sorte.rawValue
            let quand = calendrier.dateComponents(
                [.calendar, .timeZone, .year, .month, .day, .hour, .minute, .second], from: rappel.date
            )
            centre.add(UNNotificationRequest(
                identifier: rappel.id,
                content: contenu,
                trigger: UNCalendarNotificationTrigger(dateMatching: quand, repeats: false)
            ))
        }
    }
}

extension ReglagesRappels {
    /// Des préférences de l'iPhone, sans rien du compte.
    enum Cle {
        static let cours = "rappels.cours"
        static let taches = "rappels.taches"
        static let discret = "rappels.discret"
    }

    static var actuels: ReglagesRappels {
        let reglages = UserDefaults.standard
        return ReglagesRappels(
            cours: reglages.integer(forKey: Cle.cours),
            taches: reglages.bool(forKey: Cle.taches),
            discret: reglages.object(forKey: Cle.discret) as? Bool ?? true
        )
    }
}

extension View {
    /// Tient les rappels à jour tant que le compte est ouvert.
    func suiviDuSysteme(_ session: Session) -> some View { modifier(SuiviDuSysteme(session: session)) }
}

private struct SuiviDuSysteme: ViewModifier {
    let session: Session
    @State private var ecritures = 0
    @AppStorage(ReglagesRappels.Cle.cours) private var cours = 0
    @AppStorage(ReglagesRappels.Cle.taches) private var taches = false
    @AppStorage(ReglagesRappels.Cle.discret) private var discret = true

    private struct Demande: Equatable {
        let reveils: Int
        let ecritures: Int
        let reglages: ReglagesRappels
    }

    func body(content: Content) -> some View {
        content
            .onReceive(NotificationCenter.default.publisher(for: TransportTemoin.ecriture)) { _ in ecritures += 1 }
            .task(id: Demande(
                reveils: session.reveils,
                ecritures: ecritures,
                reglages: ReglagesRappels(cours: cours, taches: taches, discret: discret)
            )) {
                // Plusieurs gestes de suite : une seule relecture, quand ils s'arrêtent.
                try? await Task.sleep(for: .seconds(1))
                guard !Task.isCancelled else { return }
                await Systeme.actualiser(session)
            }
    }
}
