import SurvolKit
import SwiftUI
import UserNotifications

/// Réglages › Rappels. La permission d'iOS se demande au premier lancement connecté (`Autorisation`).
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
            if refusees {
                Section {
                    Text("Les notifications de Survol sont coupées sur cet iPhone : aucun rappel ne s’affichera. Pour les rallumer, ouvre les réglages de l’iPhone et active « Autoriser les notifications ».")
                        .foregroundStyle(Jeton.texte)
                    Button("Ouvrir les réglages de l’iPhone") {
                        if let adresse = URL(string: UIApplication.openNotificationSettingsURLString) { ouvrir(adresse) }
                    }
                }
            }
            Section {
                Picker("Avant un événement", selection: $cours) {
                    Text("Jamais").tag(0)
                    ForEach([5, 10, 15, 30], id: \.self) { Text("\($0) min").tag($0) }
                    Text("1 h").tag(60)
                }
                .pickerStyle(.menu)
                Toggle("À l’échéance d’une tâche", isOn: $taches)
            } footer: {
                Text("Les cours comptent, pas les journées entières. Une tâche sans heure se rappelle à 9 h. Si ton emploi du temps change, ouvre Survol pour mettre les rappels à jour.").foregroundStyle(Jeton.texte2)
            }
            Section {
                Toggle("Masquer le contenu", isOn: $discret)
            } footer: {
                Text("Sur l’écran verrouillé, un rappel dit qu’il y a quelque chose, pas quoi ; le titre s’affiche une fois l’iPhone déverrouillé. Si ton iPhone montre toujours les aperçus, le titre reste masqué partout. Sur l’écran verrouillé, les widgets et le Minuteur se masquent aussi. Les widgets de l’écran d’accueil, eux, montrent les titres.").foregroundStyle(Jeton.texte2)
            }
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .navigationTitle("Rappels")
        .navigationBarTitleDisplayMode(.inline)
        .hautDePage()
        .onChange(of: actif) { _, actif in
            guard actif else { return }
            Task { refusees = await Autorisation.demander() }
        }
        // Au retour des réglages de l'iPhone, l'état a pu changer.
        .task(id: phase) {
            refusees = await Autorisation.refusee()
            if !refusees { await Autorisation.allumerSiPermis() }
        }
    }
}
