import SurvolKit
import SwiftUI

/// Avant la première conversation : le texte du serveur, en entier, puis son bouton. Rien de ce texte n'est écrit par l'app.
struct VueAccord: View {
    let accord: AccordMessagerie
    let modele: ModeleMessages

    @State private var envoi = false
    @State private var erreur: String?

    var body: some View {
        List {
            Section {
                Text(accord.title).font(.title2.bold()).accessibilityAddTraits(.isHeader)
                ForEach(accord.paragraphs, id: \.self) { Text($0) }
            }
            .foregroundStyle(Jeton.texte)
            .listRowBackground(Jeton.carte)
            Section {
                LigneExterne(titre: "Conditions d’utilisation", adresse: PagesDuSite.url("/cgu", serveur: modele.session.serveur))
                LigneExterne(titre: "Politique de confidentialité", adresse: PagesDuSite.url("/confidentialite", serveur: modele.session.serveur))
            }
            .listRowBackground(Jeton.carte)
            Section {
                Button(action: accepter) {
                    // Le texte garde sa place pendant l'envoi : le bouton ne change pas de taille.
                    Text(accord.agree)
                        .opacity(envoi ? 0 : 1)
                        .overlay { if envoi { ProgressView() } }
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.plein)
                .controlSize(.large)
                .disabled(envoi)
                .accessibilityLabel(envoi ? "Envoi en cours" : accord.agree)
                .listRowInsets(EdgeInsets())
                .listRowBackground(Color.clear)
            } footer: {
                if let erreur { Text(erreur).foregroundStyle(Jeton.danger) }
            }
        }
        .accessibilityIdentifier("ecran-accord-messages")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .contentMargins(.bottom, 88, for: .scrollContent)
        .refreshable { await modele.charger() }
        .bandeauHorsLigne(modele.horsLigne)
    }

    private func accepter() {
        guard !envoi else { return }
        envoi = true
        erreur = nil
        Task {
            erreur = await modele.accepter(accord)
            if let erreur { AccessibilityNotification.Announcement(erreur).post() }
            envoi = false
        }
    }
}

/// Dans Réglages › Compte : l'accord donné, et le retirer.
struct SectionAccordMessagerie: View {
    let accord: AccordDonne
    let modele: ModeleCompte
    let espaces: EspaceActif

    @State private var confirmer = false
    @State private var envoi = false
    @State private var erreur: String?

    var body: some View {
        Section {
            LabeledContent("Accord donné le", value: Date(timeIntervalSince1970: Double(accord.accepted_at)).formatted(date: .long, time: .omitted))
                .foregroundStyle(Jeton.texte)
            Button("Retirer mon accord", role: .destructive) { confirmer = true }
                .disabled(envoi)
                .confirmationDialog("Retirer ton accord ?", isPresented: $confirmer, titleVisibility: .visible) {
                    Button("Retirer mon accord", role: .destructive, action: retirer)
                } message: {
                    Text(accord.withdraw)
                }
        } header: {
            EnTete(titre: "Messagerie")
        } footer: {
            if let erreur { Text(erreur).foregroundStyle(Jeton.danger) }
        }
    }

    private func retirer() {
        guard !envoi else { return }
        envoi = true
        Task {
            erreur = await modele.retirerLAccord()
            if erreur == nil { espaces.retraitsDAccord += 1 }
            envoi = false
        }
    }
}
