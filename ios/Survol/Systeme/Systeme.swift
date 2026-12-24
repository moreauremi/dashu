import ActivityKit
import SurvolKit
import SwiftUI
import UserNotifications
import WidgetKit

/// Ce que l'app pose dans l'iPhone, hors de ses écrans : les rappels, le compteur de l'écran verrouillé et l'extrait du
/// widget. Posé d'un bloc, effacé d'un bloc.
@MainActor
enum Systeme {
    /// Relit l'agenda et les tâches, puis remplace tout. Sans réseau ni copie, ce qui est déjà posé reste.
    static func actualiser(_ session: Session) async {
        let maintenant = Date()
        do {
            let agenda = try await session.client.agendaProche(depuis: Paris.jour(maintenant))
            let lues: Lu<[Tache]> = try await session.client.derniere("/tasks", ["status": "all"])
            let espaces = try await session.client.espacesVisibles()
            let apercus = await Autorisation.apercus()
            let seance = await seanceEnCours(session)
            // Déconnecté pendant la lecture : on ne repose rien. Aucune attente entre ce contrôle et la pose.
            guard !Task.isCancelled, session.etat == .connectee else { return }
            let visibles = Set(espaces.map(\.slug))
            let evenements = agenda.evenements.filter { visibles.contains($0.space) }
            let taches = lues.valeur.filter { visibles.contains($0.space) }
            var reglages = ReglagesRappels.actuels
            reglages.discret = Self.neutre(discret: reglages.discret, apercus: apercus)
            poser(Rappels.programme(evenements: evenements, taches: taches, reglages: reglages, maintenant: maintenant))
            suivre(seance)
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

    /// iOS cache les aperçus sur l'écran verrouillé : le vrai titre peut y être, il montre à la place le texte de la catégorie.
    /// Il les montre toujours : « Masquer le contenu » garde le texte neutre partout (exigence 25).
    static func neutre(discret: Bool, apercus: UNShowPreviewsSetting) -> Bool {
        switch apercus {
        case .whenAuthenticated, .never: false
        case .always: discret
        @unknown default: discret
        }
    }

    /// Ce que dit l'écran verrouillé quand iOS cache les aperçus, sans même le titre.
    private static var categories: Set<UNNotificationCategory> {
        func categorie(_ nom: String, _ texte: String) -> UNNotificationCategory {
            UNNotificationCategory(
                identifier: nom, actions: [], intentIdentifiers: [], hiddenPreviewsBodyPlaceholder: texte, options: []
            )
        }
        return [
            categorie("cours", "Un événement commence bientôt"),
            categorie("tache", "Une tâche arrive à échéance"),
            categorie("taches", "Tu as des tâches pour aujourd’hui"),
            categorie("minuteur", "Séance terminée"),
        ]
    }

    /// À la déconnexion : plus rien du compte hors de l'app.
    static func effacer() {
        Demandes.partagees.action = nil
        // Une note ou une tâche pas encore ouverte ne s'ouvre pas chez le compte suivant.
        Demandes.partagees.destination = nil
        suivre(nil)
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

    // MARK: La séance du minuteur

    /// La dernière posée : sans réseau, elle vaut mieux qu'une copie d'avant le geste.
    private static var seance: Compteur?
    /// Les changements de l'écran verrouillé partent un par un, dans l'ordre des gestes.
    private static var activite: Task<Void, Never>?

    /// Dès le geste, sans attendre `actualiser` : l'iPhone peut se verrouiller aussitôt. iOS garde la notification de fin et le
    /// compteur même app fermée. `lancer` : un geste montre le compteur ; une relecture ne ranime pas celui qu'on a balayé.
    static func suivre(_ compteur: Compteur?, lancer: Bool = false) {
        seance = compteur
        let maintenant = Date()
        let discret = ReglagesRappels.actuels.discret
        UNUserNotificationCenter.current().removePendingNotificationRequests(withIdentifiers: [Rappels.idMinuteur])
        if let fin = Rappels.finDeSeance(compteur, discret: discret, maintenant: maintenant) { ajouter([fin]) }
        let affichee = compteur?.affichee(a: maintenant, discret: discret)
        let precedente = activite
        activite = Task {
            await precedente?.value
            await montrer(affichee, lancer: lancer)
        }
    }

    /// « Masquer le contenu » vient de changer. Sans séance connue, rien : juste après un lancement, on effacerait le compteur.
    static func reposerLaSeance() {
        if let seance { suivre(seance) }
    }

    /// iOS peut refuser (réglage coupé, app en arrière-plan, compte Apple) : le minuteur et sa notification n'en dépendent pas,
    /// rien ne se dit. Hors du fil principal : une `Activity` ne passe pas d'un fil à l'autre.
    private nonisolated static func montrer(_ seance: SeanceAffichee?, lancer: Bool) async {
        let connues = Activity<SeanceEnDirect>.activities
        guard let seance else {
            for activite in connues { await activite.end(nil, dismissalPolicy: .immediate) }
            return
        }
        let contenu = ActivityContent(state: seance, staleDate: seance.pause == nil ? seance.fin : nil)
        let visibles = connues.filter { $0.activityState == .active || $0.activityState == .stale }
        for activite in visibles { await activite.update(contenu) }
        if visibles.isEmpty, lancer, ActivityAuthorizationInfo().areActivitiesEnabled {
            _ = try? Activity.request(attributes: SeanceEnDirect(), content: contenu, pushType: nil)
        }
    }

    /// Une séance démarrée sur l'ordinateur sonne donc ici aussi, si l'app s'est ouverte depuis.
    private static func seanceEnCours(_ session: Session) async -> Compteur? {
        do {
            let lu: Lu<EtatMinuteur> = try await session.client.derniere("/minuteur")
            if lu.horsLigne, let seance { return seance }
            return lu.valeur.session.map { Compteur(seance: $0, recue: lu.date) }
        } catch ErreurSurvol.refus {
            // Le module est éteint.
            return nil
        } catch {
            return seance
        }
    }

    private static func poser(_ rappels: [Rappel]) {
        UNUserNotificationCenter.current().removeAllPendingNotificationRequests()
        ajouter(rappels)
    }

    private static func ajouter(_ rappels: [Rappel]) {
        let centre = UNUserNotificationCenter.current()
        centre.setNotificationCategories(categories)
        // Un instant précis, en temps universel : ni le voyage ni le changement d'heure ne le déplacent.
        var calendrier = Calendar(identifier: .gregorian)
        calendrier.timeZone = .gmt
        for rappel in rappels {
            let contenu = UNMutableNotificationContent()
            contenu.title = rappel.titre
            contenu.body = rappel.texte
            contenu.sound = .default
            contenu.threadIdentifier = rappel.sorte.rawValue
            // Le début de l'identifiant : « cours », « tache » ou « taches ».
            contenu.categoryIdentifier = String(rappel.id.prefix { $0 != "|" })
            contenu.userInfo = ["jour": "\(rappel.jour)"]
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
        static let demandee = "rappels.demandee"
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
            // Tout de suite : l'iPhone peut se verrouiller avant la relecture.
            .onChange(of: discret) { Systeme.reposerLaSeance() }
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
