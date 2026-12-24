import SurvolKit
import SwiftUI

/// Un écran qui n'a rien à montrer parce que le chargement a échoué : ce qui manque, pourquoi, et « Réessayer ».
struct EchecDEcran: View {
    let titre: String
    let erreur: ErreurSurvol
    /// À la place de `phraseDEcran` : `erreur.phrase` quand un 404 dit que l'élément n'existe plus.
    var phrase: String?
    let reessayer: @MainActor () async -> Void

    var body: some View {
        ContentUnavailableView {
            Label(titre, systemImage: erreur == .horsLigne ? "wifi.exclamationmark" : "exclamationmark.triangle")
        } description: {
            Text(phrase ?? erreur.phraseDEcran).foregroundStyle(Jeton.texte2)
        } actions: {
            Button("Réessayer") { Task { await reessayer() } }.buttonStyle(.plein).controlSize(.large)
        }
    }
}
