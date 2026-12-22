import AuthenticationServices
import SwiftUI

/// Le premier écran : l'app, une phrase, un bouton. Aucun champ de mot de passe : la page de Survol
/// s'ouvre dans la fenêtre sécurisée du système.
struct EcranConnexion: View {
    let session: Session
    @Environment(\.webAuthenticationSession) private var fenetre

    var body: some View {
        GeometryReader { ecran in
            // En très grand texte, tout défile ; sinon, le bouton reste en bas.
            ScrollView {
                VStack(spacing: 32) {
                    Spacer(minLength: 0)
                    presentation
                    // Deux ressorts dessous, un dessus : le nom se tient au tiers haut.
                    Spacer(minLength: 0)
                    Spacer(minLength: 0)
                    actions
                }
                .frame(maxWidth: 480)
                .padding(.horizontal, 24)
                .padding(.vertical, 32)
                .frame(maxWidth: .infinity, minHeight: ecran.size.height)
            }
            .scrollBounceBehavior(.basedOnSize)
        }
        .background(Jeton.fond)
    }

    private var presentation: some View {
        VStack(spacing: 12) {
            Logo()
                .padding(.bottom, 8)
                .accessibilityAddTraits(.isHeader)
            Text("Tes cours, tes tâches et tes notes, au\u{00A0}même\u{00A0}endroit.")
                .font(.body)
                .foregroundStyle(Jeton.texte2)
        }
        .multilineTextAlignment(.center)
    }

    private var actions: some View {
        VStack(spacing: 16) {
            if let message = session.message {
                Label(message, systemImage: "exclamationmark.circle")
                    .font(.subheadline)
                    .foregroundStyle(Jeton.texte)
                    .accessibilityAddTraits(.updatesFrequently)
                    .transition(.opacity)
            }
            Button {
                Task { await session.seConnecter(fenetre) }
            } label: {
                // Le texte garde sa place sous la roue : le bouton ne change pas de taille.
                Text(session.message == nil ? "Se connecter" : "Réessayer")
                    .opacity(session.connexionEnCours ? 0 : 1)
                    .overlay {
                        if session.connexionEnCours { ProgressView().accessibilityLabel("Connexion en cours") }
                    }
                    .fontWeight(.semibold)
                    .foregroundStyle(Jeton.accentTexte)
            }
            .buttonStyle(.glassProminent)
            .buttonSizing(.flexible)
            .controlSize(.extraLarge)
            .disabled(session.connexionEnCours)

            Text("La page de connexion de Survol s’ouvre dans une fenêtre sécurisée du système.")
                .font(.footnote)
                .foregroundStyle(Jeton.texte2)
                .multilineTextAlignment(.center)
        }
        .animation(.smooth, value: session.message)
        .sensoryFeedback(.error, trigger: session.message) { _, message in message != nil }
        .onChange(of: session.message) { _, message in
            if let message { AccessibilityNotification.Announcement(message).post() }
        }
    }
}
