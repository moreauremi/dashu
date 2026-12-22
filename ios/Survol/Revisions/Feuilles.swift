import SurvolKit
import SwiftUI

/// Créer un paquet, le renommer ou le déplacer dans un autre espace (c'est ainsi qu'on le partage).
struct FeuillePaquet: View {
    /// `nil` : un nouveau.
    let paquet: Paquet?
    let modele: ModeleRevisions
    let espaces: EspaceActif

    @State private var nom: String
    @State private var espace: String

    init(paquet: Paquet?, modele: ModeleRevisions, espaces: EspaceActif) {
        self.paquet = paquet
        self.modele = modele
        self.espaces = espaces
        _nom = State(initialValue: paquet?.name ?? "")
        _espace = State(initialValue: paquet?.space ?? espaces.slug)
    }

    var body: some View {
        FeuilleDeSaisie(titre: paquet == nil ? "Nouveau paquet" : "Paquet", pret: !nom.sansBords.isEmpty, enregistrer: enregistrer) { premier in
            Section { TextField("Nom du paquet", text: $nom).focused(premier) }
            if paquet?.can_manage != false {
                Section {
                    ChoixDeLEspace(espaces: espaces, slug: $espace)
                } footer: {
                    Text("Les membres de cet espace verront le paquet. Chacun garde sa propre progression.").foregroundStyle(Jeton.texte2)
                }
            }
        }
    }

    private func enregistrer() async -> ErreurSurvol? {
        let choisi = nom.sansBords, destination = espace, avant = paquet
        return await modele.modifier { client in
            if let avant {
                let _: Paquet = try await client.ecrire(
                    .patch, "/revisions/decks/\(avant.id)", ModifPaquet(name: choisi, space: destination == avant.space ? nil : destination)
                )
            } else {
                let _: Paquet = try await client.ecrire(.post, "/revisions/decks", NouveauPaquet(name: choisi, space: destination))
            }
        }
    }
}

/// Une fiche : la question, puis la réponse.
struct FeuilleFiche: View {
    let paquet: Int
    /// `nil` : une nouvelle.
    let fiche: Fiche?
    let modele: ModeleRevisions
    let fait: () -> Void

    @State private var question: String
    @State private var reponse: String

    init(paquet: Int, fiche: Fiche?, modele: ModeleRevisions, fait: @escaping () -> Void) {
        self.paquet = paquet
        self.fiche = fiche
        self.modele = modele
        self.fait = fait
        _question = State(initialValue: fiche?.question ?? "")
        _reponse = State(initialValue: fiche?.answer ?? "")
    }

    var body: some View {
        FeuilleDeSaisie(
            titre: fiche == nil ? "Nouvelle fiche" : "Fiche", pret: !question.sansBords.isEmpty && !reponse.sansBords.isEmpty,
            enregistrer: enregistrer
        ) { premier in
            Section("Question") { TextField("Question", text: $question, axis: .vertical).lineLimit(2...8).focused(premier) }
            Section("Réponse") { TextField("Réponse", text: $reponse, axis: .vertical).lineLimit(3...12) }
        }
    }

    private func enregistrer() async -> ErreurSurvol? {
        let texte = TexteFiche(question: question.sansBords, answer: reponse.sansBords)
        let methode: Methode = fiche == nil ? .post : .patch
        let chemin = fiche.map { "/revisions/cards/\($0.id)" } ?? "/revisions/decks/\(paquet)/cards"
        let echec = await modele.modifier { client in
            let _: Fiche = try await client.ecrire(methode, chemin, texte)
        }
        if echec == nil { fait() }
        return echec
    }
}

/// Le cadre des deux feuilles : fermer, enregistrer, et l'erreur du serveur sans perdre ce qui est tapé.
private struct FeuilleDeSaisie<Champs: View>: View {
    let titre: String
    let pret: Bool
    let enregistrer: @MainActor () async -> ErreurSurvol?
    @ViewBuilder let champs: (FocusState<Bool>.Binding) -> Champs

    @State private var envoi = false
    @State private var erreur: String?
    @FocusState private var premier: Bool
    @Environment(\.dismiss) private var fermer

    var body: some View {
        NavigationStack {
            Form {
                Group {
                    champs($premier)
                    if let erreur { Section { Text(erreur).foregroundStyle(Jeton.danger) } }
                }
                .listRowBackground(Jeton.carteFeuille)
            }
            .fondDeFeuille()
            .navigationTitle(titre)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(role: .close) { fermer() }.tint(Jeton.texte)
                }
                ToolbarItem(placement: .confirmationAction) {
                    if envoi {
                        ProgressView().accessibilityLabel("Enregistrement en cours")
                    } else {
                        Button("Enregistrer", action: envoyer).buttonStyle(.plein).disabled(!pret)
                    }
                }
            }
        }
        .presentationDetents([.medium, .large])
        .interactiveDismissDisabled(envoi || pret)
        .onAppear { premier = true }
    }

    private func envoyer() {
        guard pret, !envoi else { return }
        envoi = true
        erreur = nil
        Task {
            let echec = await enregistrer()
            envoi = false
            if let echec {
                erreur = echec.phrase
                AccessibilityNotification.Announcement(echec.phrase).post()
            } else {
                fermer()
            }
        }
    }
}

private extension String {
    var sansBords: String { trimmingCharacters(in: .whitespacesAndNewlines) }
}
