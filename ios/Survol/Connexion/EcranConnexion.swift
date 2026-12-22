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
            }
            Button {
                Task { await session.seConnecter(fenetre) }
            } label: {
                Group {
                    if session.connexionEnCours {
                        ProgressView().accessibilityLabel("Connexion en cours")
                    } else {
                        Text(session.message == nil ? "Se connecter" : "Réessayer")
                    }
                }
                .fontWeight(.semibold)
                .foregroundStyle(Jeton.accentTexte)
            }
            .buttonStyle(.glassProminent)
            .buttonSizing(.flexible)
            .controlSize(.extraLarge)
            .disabled(session.connexionEnCours)

            Text("La page de connexion de Survol s’ouvre dans une fenêtre sécurisée. L’app ne voit jamais ton mot de passe.")
                .font(.footnote)
                .foregroundStyle(Jeton.texte2)
                .multilineTextAlignment(.center)
        }
        .onChange(of: session.message) { _, message in
            if let message { AccessibilityNotification.Announcement(message).post() }
        }
    }
}
