import SurvolKit
import SwiftUI

/// Les membres, le silence, signaler, bloquer, quitter.
struct FicheConversation: View {
    let modele: ModeleConversation
    @State private var quitte = false
    @State private var aSignaler: CibleSignalement?
    @State private var aBloquer: MembreConversation?
    @Environment(\.dismiss) private var fermer

    private var signalable: Bool { !modele.messages.motifs.isEmpty }

    var body: some View {
        NavigationStack {
            List {
                if let conversation = modele.fil?.conversation {
                    if conversation.groupe {
                        Section(entete: "Membres") {
                            ForEach(conversation.members) { membre($0) }
                        }
                        .listRowBackground(Jeton.carteFeuille)
                    }
                    Section {
                        if !modele.messages.espaces.lectureSeule {
                            Toggle("Silencieuse", isOn: Binding(get: { conversation.muted }, set: { oui in Task { await modele.taire(oui) } }))
                        }
                    } footer: {
                        Text("Pas de notification, et ses messages ne comptent pas dans la pastille de l’onglet.").foregroundStyle(Jeton.texte2)
                    }
                    .listRowBackground(Jeton.carteFeuille)
                    Section {
                        if signalable {
                            Button("Signaler la conversation", systemImage: "flag") { aSignaler = CibleSignalement(.conversation, modele.id) }
                                .foregroundStyle(Jeton.texte)
                            if conversation.ouverte, let autre = modele.autre {
                                Button("Bloquer \(autre.name)", systemImage: "hand.raised") { aBloquer = autre }
                                    .foregroundStyle(Jeton.texte)
                            }
                        }
                        if conversation.groupe, !modele.messages.espaces.lectureSeule {
                            Button("Quitter le groupe", role: .destructive) { quitte = true }
                                .foregroundStyle(Jeton.danger)
                        }
                    }
                    .listRowBackground(Jeton.carteFeuille)
                }
            }
            .fondDeFeuille()
            .navigationTitle(modele.fil?.conversation.title ?? "")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(role: .close) { fermer() }.tint(Jeton.texte)
                }
            }
            .confirmationDialog("Quitter ce groupe ?", isPresented: $quitte, titleVisibility: .visible) {
                Button("Quitter le groupe", role: .destructive) {
                    Task {
                        await modele.quitter()
                        fermer()
                    }
                }
                Button("Annuler", role: .cancel) {}
            } message: {
                Text("Tu ne liras plus ses messages. Pour revenir, il faudra une nouvelle invitation.")
            }
        }
        .presentationDetents([.medium, .large])
        .sheet(item: $aSignaler) { FeuilleSignalement(cible: $0, messages: modele.messages) }
        .sheet(item: $aBloquer) { membre in
            FeuilleBlocage(compte: membre.id, nom: membre.name, messages: modele.messages) { Task { await modele.charger() } }
        }
    }

    private func membre(_ membre: MembreConversation) -> some View {
        HStack(spacing: 12) {
            PastillePersonne(initiales: membre.initials, couleur: membre.color)
            VStack(alignment: .leading) {
                Text(membre.id == modele.moi ? "Toi" : membre.name).foregroundStyle(Jeton.texte)
                if membre.owner || membre.pending {
                    Text(membre.pending ? "Invitation envoyée" : "Responsable").font(.subheadline).foregroundStyle(Jeton.texte2)
                }
            }
            Spacer()
            if membre.id != modele.moi, signalable {
                Menu {
                    Button("Signaler", systemImage: "flag") { aSignaler = CibleSignalement(.person, membre.id) }
                    Button("Bloquer", systemImage: "hand.raised") { aBloquer = membre }
                } label: {
                    Image(systemName: "ellipsis").foregroundStyle(Jeton.texte2).frame(minWidth: 44, minHeight: 44).contentShape(.rect)
                }
                .accessibilityLabel("Signaler ou bloquer \(membre.name)")
            }
        }
    }
}
