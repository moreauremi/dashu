import SurvolKit
import SwiftUI

/// Avant la première conversation : le texte du serveur, en entier, puis son bouton. Rien de ce texte n'est écrit par l'app.
struct VueAccord: View {
    let accord: AccordMessagerie
    let modele: ModeleMessages

    @State private var envoi = false
    @State private var erreur: String?
    /// La réponse à la question facultative ; rien n'est choisi d'avance.
    @State private var demandes: Bool?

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
            if let question = accord.requests {
                Section {
                    choix(question.yes, true)
                    choix(question.no, false)
                } header: {
                    EnTete(titre: question.title)
                } footer: {
                    Text(question.help).foregroundStyle(Jeton.texte2)
                }
                .listRowBackground(Jeton.carte)
            }
            Section {
                Button { envoyer { await modele.accepter(accord, demandes: demandes) } } label: {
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
                .listRowSeparator(.hidden)
                if let refus = accord.decline {
                    Button(refus) { envoyer { await modele.refuser() } }
                        .buttonStyle(.borderless)
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .disabled(envoi)
                        .listRowBackground(Color.clear)
                }
            } footer: {
                if let erreur {
                    Text(erreur).foregroundStyle(Jeton.danger)
                } else if accord.decline == nil {
                    Text("Messages est fermé. Tu peux l’ouvrir ici quand tu veux.").foregroundStyle(Jeton.texte2)
                }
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

    private func choix(_ titre: String, _ valeur: Bool) -> some View {
        let choisi = demandes == valeur
        return Button { demandes = choisi ? nil : valeur } label: {
            HStack {
                Text(titre).foregroundStyle(Jeton.texte)
                Spacer()
                Image(systemName: choisi ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(choisi ? AnyShapeStyle(.tint) : AnyShapeStyle(Jeton.texte3))
                    .accessibilityHidden(true)
            }
            .contentShape(.rect)
        }
        .disabled(envoi)
        .accessibilityAddTraits(choisi ? .isSelected : [])
    }

    private func envoyer(_ reponse: @escaping @MainActor () async -> String?) {
        guard !envoi else { return }
        envoi = true
        erreur = nil
        Task {
            erreur = await reponse()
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
            if let date = accord.accepted_at {
                LabeledContent {
                    Text(Date(timeIntervalSince1970: Double(date)).formatted(date: .long, time: .omitted)).foregroundStyle(Jeton.texte2)
                } label: {
                    Text("Accord donné le").foregroundStyle(Jeton.texte)
                }
            }
            Button("Retirer mon accord", role: .destructive) { confirmer = true }
                .foregroundStyle(Jeton.danger)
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
