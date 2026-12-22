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
            Embleme()
                .padding(.bottom, 16)
            Text("Survol")
                .font(.largeTitle.bold())
                .foregroundStyle(Jeton.texte)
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

/// L'icône de l'app, dessinée : l'aile de Survol sur son carré.
private struct Embleme: View {
    @Environment(\.colorScheme) private var theme

    var body: some View {
        let carre = RoundedRectangle(cornerRadius: 24, style: .continuous)
        Aile()
            .fill(theme == .dark ? .white : Color(red: 0.043, green: 0.043, blue: 0.059))
            .frame(width: 60, height: 60)
            .frame(width: 104, height: 104)
            .background {
                if theme == .dark {
                    carre.fill(Jeton.carte)
                } else {
                    carre
                        .fill(LinearGradient(
                            colors: [Color(red: 0.984, green: 0.98, blue: 0.969), Color(red: 0.914, green: 0.902, blue: 0.871)],
                            startPoint: .top, endPoint: .bottom
                        ))
                        .shadow(color: .black.opacity(0.12), radius: 24, y: 12)
                }
            }
            .accessibilityHidden(true)
    }
}

/// Le tracé du symbole figé (`survol-symbole-noir.svg`), ramené à son cadre.
private struct Aile: Shape {
    func path(in rect: CGRect) -> Path {
        let cadre = CGRect(x: 13.9, y: 5.57, width: 204.46, height: 208)
        let echelle = min(rect.width / cadre.width, rect.height / cadre.height)
        func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            CGPoint(x: rect.midX + (x - cadre.midX) * echelle, y: rect.midY + (y - cadre.midY) * echelle)
        }
        var trace = Path()
        trace.move(to: p(30.17, 5.57))
        trace.addCurve(to: p(218.36, 137.87), control1: p(139.48, 54.39), control2: p(218.36, 99.67))
        trace.addCurve(to: p(13.9, 213.57), control1: p(218.36, 181.03), control2: p(120.02, 207.56))
        trace.addCurve(to: p(144.78, 109.57), control1: p(45.73, 188.1), control2: p(144.78, 142.82))
        trace.addCurve(to: p(30.17, 5.57), control1: p(144.78, 80.21), control2: p(88.18, 37.76))
        trace.closeSubpath()
        return trace
    }
}
