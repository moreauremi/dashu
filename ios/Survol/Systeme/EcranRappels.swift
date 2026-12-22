import SurvolKit
import SwiftUI
import UserNotifications

/// Réglages › Rappels. La permission d'iOS se demande ici, au premier rappel choisi, jamais au lancement.
struct EcranRappels: View {
    @AppStorage(ReglagesRappels.Cle.cours) private var cours = 0
    @AppStorage(ReglagesRappels.Cle.taches) private var taches = false
    @AppStorage(ReglagesRappels.Cle.discret) private var discret = true
    @State private var refusees = false
    @Environment(\.scenePhase) private var phase
    @Environment(\.openURL) private var ouvrir

    private var actif: Bool { ReglagesRappels(cours: cours, taches: taches).actif }

    var body: some View {
        List {
            if actif, refusees {
                Section {
                    Text("Les notifications de Survol sont coupées sur cet iPhone : aucun rappel ne s’affichera.")
                        .foregroundStyle(Jeton.texte)
                    Button("Ouvrir les réglages de l’iPhone") {
                        if let adresse = URL(string: UIApplication.openNotificationSettingsURLString) { ouvrir(adresse) }
                    }
                }
            }
            Section {
                Picker("Avant un cours", selection: $cours) {
                    Text("Jamais").tag(0)
                    ForEach([5, 10, 15, 30], id: \.self) { Text("\($0) min").tag($0) }
                    Text("1 h").tag(60)
                }
                .pickerStyle(.menu)
                Toggle("À l’échéance d’une tâche", isOn: $taches)
            } footer: {
                Text("Les événements avec une heure comptent aussi. Une tâche sans heure se rappelle à 9 h. Si ton emploi du temps change, ouvre Survol pour mettre les rappels à jour.")
            }
            Section {
                Toggle("Masquer le contenu", isOn: $discret)
            } footer: {
                Text("L’écran verrouillé affiche « Cours dans 10 min », sans la matière, la salle ni le titre des tâches. Les widgets de l’écran verrouillé font de même.")
            }
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .navigationTitle("Rappels")
        .navigationBarTitleDisplayMode(.inline)
        .onChange(of: actif) { _, actif in
            guard actif else { return }
            Task { refusees = await Autorisation.demander() }
        }
        // Au retour des réglages de l'iPhone, l'état a pu changer.
        .task(id: phase) { refusees = await Autorisation.refusee() }
    }
}

/// La permission des notifications. Hors du fil principal : les objets du système n'en sortent pas.
private enum Autorisation {
    /// iOS n'affiche sa question qu'une fois ; ensuite il rend la réponse déjà donnée. Vrai si c'est non.
    static func demander() async -> Bool {
        _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])
        return await refusee()
    }

    static func refusee() async -> Bool {
        await UNUserNotificationCenter.current().notificationSettings().authorizationStatus == .denied
    }
}
