import SurvolKit
import SwiftUI

extension View {
    /// Une annonce de l'administrateur, en une ligne sous la barre d'outils ; un toucher l'ouvre en entier.
    func bandeauAnnonces(_ session: Session) -> some View { modifier(BandeauAnnonces(session: session)) }
}

/// Demander les annonces les note comme affichées : l'appel ne part que si cet écran est devant, l'app active et rien
/// par-dessus. Le bandeau est une barre, pas une ligne de la liste : il reste visible quand elle défile, et une section vide
/// n'empêche pas l'appel de partir. Celles déjà comprises se relisent sur le site.
private struct BandeauAnnonces: ViewModifier {
    let session: Session

    @State private var annonces: [Annonce] = []
    @State private var ouverte: Annonce?
    /// Le réveil pour lequel le serveur a déjà répondu.
    @State private var demandee: Int?
    @Environment(\.scenePhase) private var phase

    private struct Demande: Equatable {
        let reveils: Int
        let active: Bool
    }

    func body(content: Content) -> some View {
        content
            .safeAreaBar(edge: .top) { bandeau }
            .animation(.smooth, value: annonces)
            .sheet(item: $ouverte) { annonce in
                FeuilleAnnonce(annonce: annonce, session: session) { comprise(annonce) }
            }
            .task(id: Demande(reveils: session.reveils, active: phase == .active)) { await demander() }
    }

    @ViewBuilder
    private var bandeau: some View {
        if let annonce = annonces.first {
            Button { ouverte = annonce } label: {
                Label {
                    Text(annonce.titre).lineLimit(2).multilineTextAlignment(.leading).frame(maxWidth: .infinity, alignment: .leading)
                } icon: {
                    Image(systemName: "megaphone")
                }
                .font(.subheadline)
                .foregroundStyle(Jeton.texte)
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .frame(minHeight: 44)
                .modifier(VerreLisible(forme: .rect(cornerRadius: 22)))
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .padding(.horizontal)
            .padding(.bottom, 8)
            .accessibilityLabel("Annonce : \(annonce.titre)")
            .accessibilityHint("Ouvre le message")
            .transition(.move(edge: .top).combined(with: .opacity))
        }
    }

    private func demander() async {
        guard phase == .active, demandee != session.reveils, Self.rienParDessus else { return }
        let reveil = session.reveils
        do {
            var dernier: Lu<ListeAnnonces>?
            let flux: AsyncThrowingStream<Lu<ListeAnnonces>, Error> = session.client.lire("/annonces", [:])
            for try await lu in flux { dernier = lu }
            // Une copie de l'iPhone peut montrer une annonce déjà comprise ailleurs : seul le serveur compte.
            guard let dernier, !dernier.horsLigne, !Task.isCancelled else { return }
            annonces = dernier.valeur.annonces.filter(\.a_lire)
            demandee = reveil
        } catch {
            // Rien à dire : l'Accueil marche sans elles, et un serveur plus ancien répond 404.
            session.noter(error)
        }
    }

    /// Une feuille ou la recherche ouverte cacherait le bandeau.
    private static var rienParDessus: Bool {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.allSatisfy { $0.keyWindow?.rootViewController?.presentedViewController == nil }
    }

    /// La ligne part tout de suite ; si le serveur ne l'a pas su, elle reviendra au prochain réveil.
    private func comprise(_ annonce: Annonce) {
        annonces.removeAll { $0.id == annonce.id }
        Task {
            do {
                let _: Vide = try await session.client.ecrire(.post, "/annonces/\(annonce.id)/lue", Vide())
            } catch {
                session.noter(error)
            }
        }
    }
}

private struct FeuilleAnnonce: View {
    let annonce: Annonce
    let session: Session
    let comprise: () -> Void
    @Environment(\.dismiss) private var fermer

    private var page: URL? {
        guard let lien = annonce.lien else { return nil }
        let adresse = PagesDuSite.url(lien, serveur: session.serveur)
        return adresse.scheme == "https" ? adresse : nil
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    Text(annonce.titre).font(.title2.bold()).accessibilityAddTraits(.isHeader)
                    Text(annonce.texte).textSelection(.enabled)
                    if let page { Link("Ouvrir la page", destination: page).frame(minHeight: 44) }
                }
                .foregroundStyle(Jeton.texte)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding()
            }
            .background(Jeton.feuille)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(role: .close) { fermer() }.tint(Jeton.texte) }
            }
            .safeAreaBar(edge: .bottom) {
                Button {
                    fermer()
                    comprise()
                } label: {
                    Text("J’ai compris").frame(maxWidth: .infinity)
                }
                .buttonStyle(.glassProminent)
                .controlSize(.large)
                .padding()
            }
        }
        .presentationDetents([.medium, .large])
        .presentationBackground(Jeton.feuille)
    }
}
