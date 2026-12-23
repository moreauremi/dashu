import SurvolKit
import WidgetKit

/// Ce que fait `CocherUneTache`, dans l'app. Le widget a la sienne, vide.
enum Coche {
    /// Un échec ne se dit pas ici : la tâche reste à cocher dans le widget. Cocher deux fois ne change rien au serveur.
    @MainActor
    static func envoyer(_ tache: Int) async {
        guard let dossier = GroupeApps.dossier else { return }
        try? await ExtraitWidget.cocher(tache, dossier: dossier) {
            let _: Tache = try await RefusSiri.traduire { client in
                try await client.ecrire(.patch, "/tasks/\(tache)", ModifTache(status: .done))
            }
        }
        WidgetCenter.shared.reloadAllTimelines()
        // Comme après Siri : les écrans, les rappels et le reste du widget suivent, même app fermée.
        await Session.partagee.reveiller()
        await Systeme.actualiser(Session.partagee)
    }
}
